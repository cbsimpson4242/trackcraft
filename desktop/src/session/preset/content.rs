// SPDX-License-Identifier: GPL-3.0-or-later
//! What a preset holds: devices, a whole track, a clip, the notes of a drum
//! clip, the shape of a curve, or a wavetable.
use crate::lang::own;
use super::{
    super::stretch::Progress,
    rack::{similar, Freight},
    whole::Whole,
    wire, *,
};
use crate::audio::{
    automation::{self, Curve, Owner, Point, Shape},
    curves::Drawing,
    instruments::{key_pad, pad_key, PADS},
    routing::{Key, Output},
    wavetable::Own,
};

type Tree = Map<String, Value>;

/// A whole track without what is written on its timeline.
#[derive(Clone)]
pub struct TrackSound {
    /// Mixer, colour, inputs and the rest. It has no clips and no devices.
    pub lane: Lane,
    /// It plays notes.
    pub keys: bool,
    pub rack: Rack,
    /// The buses that it feeds, as it calls them.
    pub buses: Vec<(u16, String)>,
}
/// What a clip plays.
#[derive(Clone)]
pub enum Matter {
    /// Nothing but its notes is of interest here. They are one phrase, unless
    /// the preset is from before clips had notes of their own.
    Notes(Box<Sequence>),
    Audio(Arc<Media>),
}
#[derive(Clone)]
pub struct ClipSound {
    /// Its places count in the audio or the notes below.
    pub clip: Clip,
    /// It is as a slot keeps it, with its loop among the launch settings, or as
    /// it lies in the arrangement. The first presets do not say so.
    pub slot: Option<bool>,
    pub matter: Matter,
    pub swing: u8,
    /// The tempo it was made for.
    pub bpm: tempo::Bpm,
    /// The devices of its track.
    pub rack: Rack,
}
/// Notes of a drum clip by pad.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub bars: u32,
    pub swing: u8,
    /// The key of each is the number of its pad.
    pub notes: Vec<Note>,
}
/// A curve without its place: both ways go from 0 to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawn {
    pub points: Vec<(f64, f32, Shape)>,
    /// Which of them have a random range, by place in the list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dice: Vec<(u32, automation::Dice)>,
    /// How long it was, in beats.
    #[serde(default)]
    pub beats: f64,
}
#[derive(Clone)]
pub enum Content {
    Rack(Kind, Box<Rack>),
    Track(Box<TrackSound>),
    /// Tracks with what is on their timeline.
    Whole(Box<Whole>),
    Clip(Box<ClipSound>),
    Pattern(Pattern),
    Curve(Drawn),
    Shape(Drawing),
    Table(Own),
}
/// Where a clip goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// On this track at a frame, or on a new one.
    Song(Option<usize>, u64),
    /// Track and scene.
    Slot(usize, usize),
}

/// The sort of preset that these devices make.
pub fn kind_of(rack: &Rack, what: Which) -> Kind {
    use crate::audio::instruments::Kind as Sound;
    match what {
        Which::All => Kind::Chain,
        Which::Rig => match rack.rigged() {
            Some(_) => Kind::Instrument,
            None => Kind::Chain,
        },
        Which::Notes(_) => Kind::Notes,
        Which::Player(_) | Which::Plugin => Kind::Plugin,
        Which::Voice => match &rack.voice {
            Some(Voice::Collected(p, _)) if p.kind == Sound::Drums => Kind::Kit,
            _ => Kind::Instrument,
        },
        Which::Pad(_) => Kind::Drum,
        Which::Insert(_) => Kind::Device,
        Which::Patch => Kind::Patch,
        Which::Module(_) => match rack.sound.modules.first() {
            Some(m) if m.hosted.is_some() => Kind::Plugin,
            _ => Kind::Device,
        },
        Which::Modulator(_) => Kind::Modulator,
    }
}

pub(in crate::session) fn joined(ranges: &mut [(u64, u64)]) -> Vec<(u64, u64)> {
    ranges.sort_unstable();
    let mut out: Vec<(u64, u64)> = vec![];
    for &(a, b) in ranges.iter().filter(|r| r.0 < r.1) {
        match out.last_mut().filter(|x| a <= x.1) {
            Some(x) => x.1 = x.1.max(b),
            None => out.push((a, b)),
        }
    }
    out
}
/// Every stretch of the media that a plain stretch of audio needs: what it
/// plays, what its fades name, and what it was stretched from, so that it can be
/// stretched again.
pub(in crate::session) fn wanted(c: &Clip, used: &mut Vec<(u64, u64)>) {
    used.push((c.offset, c.offset + c.len));
    used.extend([c.fade_in, c.fade_out].into_iter().flatten());
    if let Some(w) = &c.elastic {
        used.push(w.region());
        used.extend(w.cached());
    }
}
/// The same stretch after its audio went elsewhere.
pub(in crate::session) fn relocated(old: &Clip, place: &dyn Fn(u64) -> u64, kept: &dyn Fn(u64) -> bool) -> Clip {
    let mut c = old.clone();
    let pair = |f: Option<(u64, u64)>| f.map(|(a, b)| (place(a), place(b)));
    c.offset = place(old.offset);
    (c.fade_in, c.fade_out) = (pair(old.fade_in), pair(old.fade_out));
    if let Some(w) = &mut c.elastic {
        w.relocate(place);
    }
    c.follow(old, |at| place(old.offset) + at);
    if let Some(o) = c.tag.as_mut().and_then(|t| t.onsets.as_mut()) {
        for list in [&mut o.added, &mut o.removed] {
            list.retain(|x| kept(*x));
            list.iter_mut().for_each(|x| *x = place(*x));
        }
    }
    c
}
/// Change every plain stretch of audio in a clip.
pub(super) fn each_piece(c: &mut Clip, f: impl Fn(&Clip) -> Clip) {
    match &mut c.reel {
        Some(r) => r.set(events::List::new(r.list().iter().map(f).collect())),
        None => *c = f(c),
    }
}
impl ClipSound {
    /// A clip by itself, with its own notes or its events and as much audio as
    /// these need, and with its loop and its curves. Its takes stay behind, and
    /// what it plays of them comes along. It is linked to nothing.
    pub fn of(s: &Session, track: usize, c: &Clip) -> Result<Self> {
        Self::taken(s, track, c, false)
    }
    /// The same for a session that is only heard, see `Session::hear_clip`. It
    /// shares the audio of the track, with what is still being written.
    pub fn to_hear(s: &Session, track: usize, c: &Clip) -> Result<Self> {
        Self::taken(s, track, c, true)
    }
    fn taken(s: &Session, track: usize, c: &Clip, hear: bool) -> Result<Self> {
        let t = s.tracks.get(track).context("Select a clip")?;
        ensure!(!c.is_blank() && c.len > 0, "Select a clip");
        if let Some(why) = s.played(t).filter(|_| !t.takes_notes()) {
            bail!("Bounce {name} first. {why}", name = t.lane.name, why);
        }
        let mut rack = s.rack(Owner::Track(track), Which::All)?;
        rack.left.clear();
        let banked = t.lane.slots.iter().flatten().flatten().any(|x| x == c);
        let slot = Some(banked && !t.lane.clips.contains(c));
        if let (Ok(seq), false) = (t.sequence(), c.audio) {
            // Its beats count, at whatever tempos the song has them. A preset
            // has them at one, and lies along the map of the song it goes to.
            let (own, clip) = t.single(c)?;
            return Ok(Self {
                clip,
                slot,
                swing: t.lane.swing,
                bpm: seq.bpm,
                matter: Matter::Notes(Box::new(own)),
                rack,
            });
        }
        let mut clip = c.clone().unprinted().unlinked();
        clip.takes = None;
        clip.audio = false;
        let own = t.media_of(c);
        // On a track with notes it would be copied as a whole further on.
        if hear && !t.takes_notes() {
            clip.start = 0;
            return Ok(Self {
                clip,
                slot,
                swing: 0,
                bpm: s.bpm_at(c.start),
                matter: Matter::Audio(own.clone()),
                rack,
            });
        }
        let mut used = vec![];
        clip.pieces().iter().for_each(|e| wanted(e, &mut used));
        used.iter_mut().for_each(|r| r.1 = r.1.min(own.frames));
        let pieces = joined(&mut used);
        let place = |at: u64| {
            let mut before = 0;
            for &(a, b) in &pieces {
                if at <= b {
                    return before + at.max(a) - a;
                }
                before += b - a;
            }
            before
        };
        let kept = |at: u64| pieces.iter().any(|&(a, b)| (a..b).contains(&at));
        let mut reader = own.reader()?;
        let mut block = vec![0f32; 1 << 15];
        let media = create(String::new(), |out| {
            for &(a, b) in &pieces {
                for at in (a..b).step_by(block.len() / 2) {
                    let n = (b - at).min(block.len() as u64 / 2) as usize * 2;
                    reader.read(at, &mut block[..n])?;
                    block[..n].iter().try_for_each(|x| out.write_sample(*x))?;
                }
            }
            Ok(())
        })?
        .media;
        each_piece(&mut clip, |e| relocated(e, &place, &kept));
        clip.start = 0;
        Ok(Self {
            clip,
            slot,
            swing: 0,
            bpm: s.bpm_at(c.start),
            matter: Matter::Audio(media),
            rack,
        })
    }
    /// Whether builds from before clips had content of their own would play it
    /// as something else.
    pub(super) fn deeper(&self) -> bool {
        let c = &self.clip;
        c.reel.is_some() || c.notes.as_ref().is_some_and(|v| v.repeat.is_some() || v.ring)
    }
    pub fn beats(&self) -> f64 {
        match self.clip.elastic.as_ref().and_then(|w| w.beats()) {
            Some(beats) => beats,
            None => self.clip.len as f64 / self.bpm.beat(),
        }
    }
    pub fn name(&self) -> &str {
        &self.clip.cue().name
    }
    /// A track that plays nothing else.
    pub fn track(&self, name: String) -> Result<Track> {
        let mut t = match &self.matter {
            Matter::Notes(seq) => {
                sequence_track(name, (**seq).clone(), Default::default(), self.swing, &[])?
            }
            Matter::Audio(m) => Track::whole(name, m.clone()),
        };
        t.lane.clips = vec![self.clip.clone()];
        t.adopt()?;
        Ok(t)
    }
}

impl TrackSound {
    /// An empty track with these devices, for notes if one of them needs some.
    pub fn with(name: &str, rack: Rack) -> Self {
        Self {
            lane: Lane {
                name: name.into(),
                ..rack::blank()
            },
            keys: rack.wants_notes(),
            rack,
            buses: vec![],
        }
    }
    pub fn of(s: &Session, track: usize) -> Result<Self> {
        let t = s.tracks.get(track).context("Select a track first")?;
        let mut rack = s.rack(Owner::Track(track), Which::All)?;
        rack.left.clear();
        let mut lane = Lane {
            clips: vec![],
            // Devices are in the rack.
            rig: None,
            modular: Default::default(),
            sound: Default::default(),
            plugin: None,
            bypass: false,
            players: vec![],
            chain: vec![],
            modulation: Default::default(),
            // What is on its timeline stays there.
            slots: None,
            sequence: None,
            notes: vec![],
            automation: vec![],
            pan_curve: vec![],
            curves: vec![],
            // Its pages of remote controls are part of how it is played.
            strands: t.lane.paged(),
            effect_print: None,
            has_appended_audio: false,
            // So does its place among other tracks.
            feed: None,
            folder: 0,
            group: 0,
            comp_group: 0,
            bus: false,
            duck: false,
            solo: false,
            ..t.lane.clone()
        };
        lane.routing.id = 0;
        let r = &lane.routing;
        let sends = lane.lanes().into_iter().flat_map(|l| &l.routing.sends);
        let mut used: Vec<u16> = sends.map(|x| x.bus).collect();
        used.extend(match r.output {
            Output::Bus(id) => Some(id),
            _ => None,
        });
        used.extend(match r.dynamics.key {
            Key::Bus(id) => Some(id),
            _ => None,
        });
        if let takes::Input::Bus(id) = lane.record.input {
            used.push(id);
        }
        let buses = s.routing.buses.iter().filter(|b| used.contains(&b.id));
        if let Key::Track(id) = r.dynamics.key {
            let all = &mut rack.heard.tracks;
            let own = s.tracks.iter().find(|t| t.lane.routing.id == id);
            if let Some(t) = own.filter(|_| all.iter().all(|x| x.0 != id)) {
                all.push((id, t.lane.name.clone()));
            }
        }
        Ok(Self {
            keys: t.takes_notes(),
            rack,
            buses: buses.map(|b| (b.id, b.name.clone())).collect(),
            lane,
        })
    }
    fn uproot(&mut self) {
        let l = &mut self.lane;
        // Ports are called after what is plugged in here.
        l.midi.input.port = None;
        if let Some(o) = &mut l.midi.output {
            o.port.clear();
        }
        if let Key::Track(id) = l.routing.dynamics.key {
            // It is found again by name.
            if !self.rack.heard.tracks.iter().any(|x| x.0 == id) {
                l.routing.dynamics.key = Key::None;
            }
        }
        if let takes::Input::Track(_) = l.record.input {
            l.record.input = Default::default();
        }
        self.unplug();
    }
    /// Channels of a device mean nothing on another one.
    pub(super) fn unplug(&mut self) {
        let l = &mut self.lane;
        if let Output::Port(_) = l.routing.output {
            l.routing.output = Output::Master;
        }
        if !l.record.input.inside() {
            l.record.input = Default::default();
        }
    }
}
impl Pattern {
    /// The notes of a clip on a track with drums.
    pub fn of(s: &Session, track: usize, c: &Clip) -> Result<Self> {
        let t = s.tracks.get(track).context("Select a clip")?;
        let seq = t.sequence()?;
        ensure!(seq.percussive(), "Select a clip of a drum machine");
        let base = base(&seq);
        let (own, c) = t.single(c)?;
        // One round of what repeats, and nothing that the clip does not show.
        let (from, to) = t.played(&own, &c).context("Select a clip with notes")?;
        let part = own.part(from, to);
        let pad = |n: &Note| Note {
            key: key_pad(base, n.key) as u8,
            ..*n
        };
        let notes: Vec<Note> = part.iter().map(pad).collect();
        ensure!(!notes.is_empty(), "This clip plays no pads");
        Ok(Self {
            bars: (to - from).div_ceil(BAR),
            swing: t.lane.swing,
            notes,
        })
    }
    /// The same notes for a kit whose first pad is on this key.
    pub fn played(&self, base: u8) -> Vec<Note> {
        let up = |n: &Note| Note {
            key: pad_key(base, n.key.into()),
            ..*n
        };
        self.notes.iter().map(up).collect()
    }
}
/// The key of the first pad.
pub fn base(seq: &Sequence) -> u8 {
    seq.patch.as_ref().map_or(36, |p| p.base())
}
impl Drawn {
    /// The points between two frames, with what the curve does at both ends.
    pub fn of(points: &[Point], (from, to): (u64, u64), map: &[tempo::Section]) -> Result<Self> {
        ensure!(from < to, "Mark some time first");
        ensure!(!points.is_empty(), "There is no curve here");
        let mut all = points.to_vec();
        automation::cut(&mut all, from);
        automation::cut(&mut all, to);
        all.retain(|p| (from..=to).contains(&p.at));
        let share = |at: u64| (at - from) as f64 / (to - from) as f64;
        let random = all.iter().enumerate().filter(|(_, p)| p.dice.some());
        Ok(Self {
            dice: random.map(|(i, p)| (i as u32, p.dice)).collect(),
            points: all
                .iter()
                .map(|p| (share(p.at), p.value, p.shape))
                .collect(),
            beats: tempo::beat(map, to as f64) - tempo::beat(map, from as f64),
        })
    }
    /// The same between two other frames.
    pub fn over(&self, (from, to): (u64, u64)) -> Vec<Point> {
        let len = to.saturating_sub(from).max(1) as f64;
        let place = |x: f64| from + (x * len).round() as u64;
        let all = self.points.iter();
        let mut out: Vec<Point> = all.map(|(x, v, s)| Point::new(place(*x), *v, *s)).collect();
        for (i, dice) in &self.dice {
            if let Some(p) = out.get_mut(*i as usize) {
                p.dice = *dice;
            }
        }
        out.sort_by_key(|p| p.at);
        out.dedup_by_key(|p| p.at);
        out
    }
    fn valid(&self) -> bool {
        let p = &self.points;
        !p.is_empty()
            && p.len() <= 1 << 16
            && self.dice.iter().all(|d| (d.0 as usize) < p.len() && d.1.valid())
            && p.windows(2).all(|w| w[0].0 < w[1].0)
            && p.iter().all(|(x, v, shape)| {
                (0. ..=1.).contains(x)
                    && (0. ..=1.).contains(v)
                    && match shape {
                        Shape::Curve(c) => (-1. ..=1.).contains(c),
                        _ => true,
                    }
            })
    }
}

/// The heights of a drawn curve for a list.
pub fn picture(d: &Drawing) -> Vec<u8> {
    let all = d.picture(PICTURE).into_iter();
    all.map(|v| (v * 255.).round() as u8).collect()
}

/// The same of a wavetable: the cycle in its middle.
pub fn cycle_picture(w: &Own) -> Vec<u8> {
    let all = w.cycle(w.cycles() / 2);
    let peak = all.iter().fold(1e-6f32, |a, x| a.max(x.abs()));
    let at = |i: usize| all.get(i * all.len().saturating_sub(1) / (PICTURE - 1));
    (0..PICTURE)
        .map(|i| ((at(i).map_or(0., |x| x / peak) + 1.) * 127.5).round() as u8)
        .collect()
}

fn tree(x: &impl Serialize) -> Result<Tree> {
    match serde_json::to_value(x)? {
        Value::Object(map) => Ok(map),
        _ => bail!("This cannot be described"),
    }
}
fn take<T: serde::de::DeserializeOwned>(
    map: &mut Tree,
    key: &str,
    unknown: &mut Vec<String>,
) -> Result<T> {
    let v = map
        .remove(key)
        .with_context(|| told!("No {key} in this preset", key = own(key)))?;
    wire::read(v, unknown).with_context(|| told!("Damaged {key} in this preset", key = own(key)))
}

impl Content {
    /// The format of a file with this in it: the first one that says all of it,
    /// so that earlier builds go on reading what they understand.
    pub(super) fn format(&self) -> u32 {
        match self {
            // What something listens to has a name since then.
            _ if self.rack().is_some_and(|r| !r.heard.is_empty()) => 4,
            Self::Clip(c) if c.deeper() => 2,
            Self::Whole(w) if !w.piece.outside.is_empty() => 4,
            Self::Whole(_) => 3,
            _ => 1,
        }
    }
    pub fn kind(&self) -> Kind {
        match self {
            Self::Rack(kind, _) => *kind,
            Self::Track(_) | Self::Whole(_) => Kind::Track,
            Self::Clip(_) => Kind::Clip,
            Self::Pattern(_) => Kind::Pattern,
            Self::Curve(_) => Kind::Curve,
            Self::Shape(_) => Kind::Shape,
            Self::Table(_) => Kind::Table,
        }
    }
    pub fn rack(&self) -> Option<&Rack> {
        match self {
            Self::Rack(_, r) => Some(r),
            Self::Track(t) => Some(&t.rack),
            Self::Clip(c) => Some(&c.rack),
            _ => None,
        }
    }
    pub fn rack_mut(&mut self) -> Option<&mut Rack> {
        match self {
            Self::Rack(_, r) => Some(r),
            Self::Track(t) => Some(&mut t.rack),
            Self::Clip(c) => Some(&mut c.rack),
            _ => None,
        }
    }
    pub(super) fn uproot(&mut self) {
        if let Some(r) = self.rack_mut() {
            r.uproot();
        }
        match self {
            Self::Track(t) => t.uproot(),
            Self::Whole(w) => w.uproot(),
            _ => {}
        }
    }
    /// Plug-ins that have to be found on this computer.
    pub fn plugged(&self) -> bool {
        match self {
            Self::Whole(w) => w.piece.has_plugins(),
            _ => self.rack().is_some_and(|r| !r.plugins().is_empty()),
        }
    }
    /// See [`Rack::locate`].
    pub fn locate(&mut self, trusted: &[PathBuf], there: &[PathBuf]) {
        if let Self::Whole(w) = self {
            w.locate(trusted, there);
        } else if let Some(r) = self.rack_mut() {
            r.locate(trusted, there);
        }
    }
    pub(super) fn facts(&self, samples: usize) -> Facts {
        let mut out = Facts {
            samples: samples as u32,
            ..Facts::default()
        };
        match self {
            Self::Clip(c) => {
                out.seconds = c.clip.len as f64 / RATE as f64;
                out.beats = c.beats();
                if let Matter::Notes(s) = &c.matter {
                    out.notes = s.notes.len() as u32;
                }
            }
            Self::Pattern(p) => {
                out.beats = f64::from(p.bars * 4);
                out.notes = p.notes.len() as u32;
            }
            Self::Curve(d) => out.beats = d.beats,
            Self::Whole(w) => out = w.facts(),
            Self::Shape(d) => out.picture = picture(d),
            Self::Table(w) => out.picture = cycle_picture(w),
            _ => {}
        }
        out
    }
    pub(super) fn tree(&self, freight: &mut Freight) -> Result<Tree> {
        Ok(match self {
            Self::Rack(_, r) => r.tree(freight)?,
            Self::Track(t) => {
                let mut out = t.rack.tree(freight)?;
                out.insert("track".into(), serde_json::to_value(&t.lane)?);
                out.insert("keys".into(), t.keys.into());
                out.insert("feeds".into(), serde_json::to_value(&t.buses)?);
                out
            }
            Self::Clip(c) => {
                let mut out = c.rack.tree(freight)?;
                out.insert("clip".into(), serde_json::to_value(&c.clip)?);
                if let Some(slot) = c.slot {
                    out.insert("slot".into(), slot.into());
                }
                out.insert("tempo".into(), serde_json::to_value(c.bpm)?);
                out.insert("swing".into(), c.swing.into());
                match &c.matter {
                    Matter::Audio(m) => {
                        out.insert("audio".into(), freight.add(m).into());
                    }
                    Matter::Notes(s) => {
                        out.insert("bars".into(), s.bars.into());
                        out.insert("notes".into(), serde_json::to_value(&s.notes)?);
                        if let Some(p) = s.phrases.first().filter(|p| p.base != 0) {
                            out.insert("base".into(), p.base.into());
                        }
                    }
                }
                out
            }
            Self::Pattern(p) => tree(p)?,
            Self::Whole(w) => w.tree(),
            Self::Curve(d) => tree(d)?,
            Self::Shape(d) => tree(d)?,
            Self::Table(w) => tree(w)?,
        })
    }
    pub(super) fn read(
        kind: Kind,
        mut map: Tree,
        freight: &Freight,
        unknown: &mut Vec<String>,
    ) -> Result<Self> {
        let out = match kind {
            Kind::Track => {
                let rack = Rack::read(&mut map, freight, unknown)?;
                let mut plain = tree(&rack::blank())?;
                match map.remove("track") {
                    Some(Value::Object(own)) => plain.extend(own),
                    _ => bail!("No track in this preset"),
                }
                let lane: Lane = wire::read(Value::Object(plain), unknown)?;
                ensure!(
                    (0.0..=2.0).contains(&lane.volume)
                        && (-1.0..=1.0).contains(&lane.pan)
                        && (0.0..=1.0).contains(&lane.send)
                        && (30.0..=20000.0).contains(&lane.cutoff)
                        && lane.valid_studio_settings()
                        && lane.routing.valid()
                        && lane.midi.valid()
                        && lane.record.valid()
                        && lane.look.valid()
                        && lane.strands.valid()
                        && lane.clips.is_empty()
                        && lane.sequence.is_none(),
                    "Settings of this track are out of range"
                );
                let keys = take(&mut map, "keys", unknown)?;
                let buses = take(&mut map, "feeds", unknown).unwrap_or_default();
                Self::Track(Box::new(TrackSound {
                    lane,
                    keys,
                    rack,
                    buses,
                }))
            }
            Kind::Clip => {
                let rack = Rack::read(&mut map, freight, unknown)?;
                let mut clip: Clip = take(&mut map, "clip", unknown)?;
                clip.start = 0;
                let bpm: tempo::Bpm = take(&mut map, "tempo", unknown)?;
                let swing = take(&mut map, "swing", unknown).unwrap_or(0);
                ensure!(bpm.playable() && swing <= 60, "Bad tempo");
                let slot = match map.contains_key("slot") {
                    true => take(&mut map, "slot", unknown)?,
                    false => None,
                };
                let (matter, frames) = match map.remove("audio") {
                    Some(at) => {
                        let m = freight.find(&at)?;
                        let frames = m.frames;
                        (Matter::Audio(m), frames)
                    }
                    None => {
                        let mut s = Sequence::new(bpm, take(&mut map, "bars", unknown)?);
                        s.notes = take(&mut map, "notes", unknown)?;
                        s.tidy();
                        let base = match map.contains_key("base") {
                            true => take(&mut map, "base", unknown)?,
                            false => 0,
                        };
                        if let Some(v) = &mut clip.notes {
                            // It is linked to nothing, and has one phrase.
                            (v.phrase, v.link) = (1, 0);
                            s.phrases = vec![clips::Phrase {
                                id: 1,
                                at: 0,
                                bars: s.bars,
                                base,
                            }];
                        }
                        ensure!(s.valid(), "Notes of this clip are out of range");
                        let frames = s.frames();
                        (Matter::Notes(Box::new(s)), frames)
                    }
                };
                // Content that repeats goes on behind the end of what there is.
                let notes = match &matter {
                    Matter::Notes(s) => Some(&**s),
                    Matter::Audio(_) => None,
                };
                let loops = clip.loops() || clip.reel.is_some();
                let room = if loops { MAX_FRAMES * 2 } else { frames };
                let whole = clip.len <= MAX_FRAMES
                    && clip.offset.checked_add(clip.len).is_some_and(|end| end <= room)
                    && clip.valid_reel(frames)
                    && (clip.reel.is_none() || notes.is_none())
                    && clip.valid_view(notes, swing);
                ensure!(
                    clip.len > 0
                        && automation::valid(&clip.curves)
                        && clip.level.valid()
                        && clip.brace.is_none_or(|(a, b)| a < b)
                        && clip.elastic.as_ref().is_none_or(|w| w.valid(&clip, frames))
                        && clip.takes.is_none()
                        && [clip.fade_in, clip.fade_out]
                            .into_iter()
                            .flatten()
                            .all(|(a, b)| a < b && b <= room)
                        && whole
                        && clip.valid_launch(),
                    "Settings of this clip are out of range"
                );
                Self::Clip(Box::new(ClipSound {
                    clip,
                    slot,
                    matter,
                    swing,
                    bpm,
                    rack,
                }))
            }
            Kind::Pattern => {
                let p: Pattern = wire::read(Value::Object(std::mem::take(&mut map)), unknown)?;
                let mut s = Sequence::new(120, p.bars.clamp(1, MAX_BARS));
                s.notes.clone_from(&p.notes);
                s.tidy();
                let pads = p.notes.iter().all(|n| usize::from(n.key) < PADS);
                ensure!(
                    s.valid() && s.bars == p.bars && p.swing <= 60 && pads,
                    "Notes of this pattern are out of range"
                );
                Self::Pattern(Pattern {
                    notes: s.notes,
                    ..p
                })
            }
            Kind::Curve => {
                let d: Drawn = wire::read(Value::Object(std::mem::take(&mut map)), unknown)?;
                ensure!(d.valid(), "Points of this curve are out of range");
                Self::Curve(d)
            }
            Kind::Shape => {
                let d: Drawing = wire::read(Value::Object(std::mem::take(&mut map)), unknown)?;
                d.check()?;
                Self::Shape(d)
            }
            Kind::Table => {
                let w: Own = wire::read(Value::Object(std::mem::take(&mut map)), unknown)?;
                ensure!(w.valid() && w.cycles() > 0, "The cycles of this wavetable are damaged");
                Self::Table(w)
            }
            kind => {
                let rack = Rack::read(&mut map, freight, unknown)?;
                ensure!(!rack.is_empty(), "This preset is empty");
                Self::Rack(kind, Box::new(rack))
            }
        };
        unknown.extend(map.into_iter().map(|(k, _)| k));
        Ok(out)
    }
}

impl Track {
    /// Bring a clip of a preset onto this track with everything that it has.
    fn lay(&mut self, from: &Track, c: &Clip, bpm: tempo::Bpm) -> Result<Clip> {
        let mut carry = Default::default();
        if from.keys(c) || c.pieces().iter().all(|e| e.elastic.is_none()) {
            return self.graft_any(from, c, bpm, (0, &mut carry));
        }
        // All the audio comes along, so that it can be stretched again.
        let whole = Clip {
            len: from.media.frames,
            ..Clip::default()
        };
        let there = self.graft_any(from, &whole, bpm, (0, &mut carry))?;
        let base = there.offset;
        let mut clip = Clip {
            audio: there.audio,
            ..c.clone()
        };
        each_piece(&mut clip, |old| {
            let mut e = relocated(
                &Clip {
                    elastic: None,
                    ..old.clone()
                },
                &|x| x + base,
                &|_| true,
            );
            e.elastic.clone_from(&old.elastic);
            if let Some(w) = &mut e.elastic {
                w.delay(base);
            }
            e
        });
        Ok(clip)
    }
}
impl Session {
    /// A new track from a preset, at a place among the others. Returns where
    /// it is.
    pub fn put_track(&mut self, t: &TrackSound, to: folders::Place) -> Result<(usize, Done)> {
        let mut new = match t.keys {
            true => {
                let seq = Sequence::new(self.bpm, 1);
                let name = t.lane.name.clone();
                let mut new = sequence_track(name, seq, t.lane.voice, t.lane.swing, &[])?;
                new.lane.clips = vec![Clip::blank()];
                new
            }
            false => import_rest()?,
        };
        new.lane = Lane {
            clips: new.lane.clips,
            slots: Some(vec![]),
            sequence: new.lane.sequence,
            ..t.lane.clone()
        };
        let mut all = transfer::Tracks::alone(new, t.buses.clone());
        if let Key::Track(id) = t.lane.routing.dynamics.key {
            let own = t.rack.heard.tracks.iter().filter(|x| x.0 == id);
            all.strangers = own.cloned().collect();
        }
        let (at, lost) = self.drop_tracks(&all, to, false)?;
        let mut done = Done::default();
        // Its pages wait until the devices have their new names.
        let pages = std::mem::take(&mut self.tracks[at].lane.strands.remotes);
        if !t.rack.is_empty() {
            let put = Put::Instead {
                old: Which::All,
                keep: false,
            };
            done = self.put_rack(Owner::Track(at), &t.rack, put)?;
        }
        let shelf = &mut self.tracks[at].lane.strands;
        shelf.remotes = pages;
        shelf.rename_slots(|p| {
            let new = match p.strip() || p.envelope() {
                true => Some(p.clone()),
                false => done.param(p),
            };
            new.map(|new| *p = new).is_some()
        });
        done.lost
            .extend(lost);
        Ok((at, done))
    }
    /// A clip from a preset. Its notes keep their beats and follow the tempo of
    /// the song. Audio keeps its own speed and stretching, unless it was made
    /// to last a number of beats: it does so here as well, whatever the tempo
    /// and its changes are at this place. Without a track that can play it, it brings one
    /// along with the devices it had. Returns its track, and its number there
    /// unless it is in a slot.
    pub fn put_clip(&mut self, c: &ClipSound, to: Spot) -> Result<(usize, Option<usize>, Done)> {
        self.place_clip(c, to, false)
    }
    /// The same in a session that is only heard and never kept. Its audio is not
    /// copied, and what is stretched to the tempo here is written while it plays.
    pub fn hear_clip(&mut self, c: &ClipSound, to: Spot) -> Result<(usize, Option<usize>, Done)> {
        self.place_clip(c, to, true)
    }
    fn place_clip(
        &mut self,
        c: &ClipSound,
        to: Spot,
        hear: bool,
    ) -> Result<(usize, Option<usize>, Done)> {
        let progress = &match hear {
            true => Progress::later(),
            false => Progress::default(),
        };
        let from = c.track(c.name().into())?;
        let (track, at) = match to {
            Spot::Song(track, at) => (track, at),
            Spot::Slot(track, _) => (Some(track), 0),
        };
        ensure!(
            at + c.clip.len <= MAX_FRAMES,
            "The timeline has no room for this"
        );
        let mut done = Done::default();
        let mut fresh = false;
        // Audio is heard on every track. Notes in the song want an instrument,
        // and have one along. A slot takes whatever is put there.
        let heard = |t: &usize| {
            let there = self.tracks.get(*t).map(|t| t.takes_notes() && !t.lane.mute_keys());
            there.is_some_and(|keys| {
                keys || matches!(to, Spot::Slot(..)) || matches!(c.matter, Matter::Audio(_))
            })
        };
        let track = match track.filter(heard) {
            Some(t) => t,
            None => {
                ensure!(matches!(to, Spot::Song(..)), "Choose a track");
                let name = match (c.name(), c.rack.names().first()) {
                    ("", Some(name)) => name.clone(),
                    ("", None) => crate::lang::say("Clip").into(),
                    (name, _) => name.into(),
                };
                let sound = TrackSound {
                    lane: Lane {
                        name,
                        swing: c.swing,
                        ..rack::blank()
                    },
                    keys: matches!(c.matter, Matter::Notes(_)),
                    rack: c.rack.clone(),
                    buses: vec![],
                };
                let end = folders::Place {
                    folder: 0,
                    index: self.tracks.len(),
                };
                let (at, d) = self.put_track(&sound, end)?;
                (done, fresh) = (d, true);
                at
            }
        };
        // Its loop is where such a place has it.
        let own = &from.lane.clips[0];
        let own = match (c.slot, to) {
            (Some(true), Spot::Song(..)) => from.lane.for_lane(own),
            (Some(false), Spot::Slot(..)) => from.lane.for_slot(own),
            _ => own.clone(),
        };
        let bpm = self.pace();
        let t = &mut self.tracks[track];
        let bare = !t.takes_notes() && t.lane.all_clips().all(Clip::is_blank);
        let mut clip = match hear && bare && !from.takes_notes() {
            true => {
                t.media = from.media.clone();
                own.unprinted()
            }
            false => t.lay(&from, &own, bpm)?,
        };
        clip.start = at;
        // Curves find the settings they move on this track.
        let known = automation::every(self, Owner::Track(track));
        let mut curves: Vec<Curve> = vec![];
        for mut x in std::mem::take(&mut clip.curves) {
            let there = match fresh {
                true => done.param(&x.param),
                false => known.iter().find(|k| similar(&x.param, k)).cloned(),
            };
            match there {
                Some(p) => x.param = p,
                None => done.lost.push(told!("the curve of {label}", label = x.label)),
            }
            if curves.iter().all(|y| y.param != x.param) {
                curves.push(x);
            }
        }
        clip.curves = curves;
        let place = match to {
            Spot::Song(..) => {
                let l = &mut self.tracks[track].lane;
                l.clips.retain(|c| !c.is_blank());
                l.clips.push(clip);
                let at = l.clips.len() - 1;
                self.refit_here(track, at, progress)?;
                self.refit_events(track, progress)?;
                Some(at)
            }
            Spot::Slot(_, slot) => {
                // It is worked on as if it lay in the arrangement.
                self.tracks[track].lane.clips.push(clip);
                let last = self.tracks[track].lane.clips.len() - 1;
                let done = self.refit_here(track, last, progress);
                let clip = self.tracks[track]
                    .lane
                    .clips
                    .pop()
                    .context("Missing clip")?;
                done?;
                self.put_slot(track, slot, Some(clip.unprinted()))?;
                None
            }
        };
        Ok((track, place, done))
    }
    /// The notes of a pattern as a clip for a track with drums.
    pub fn pattern_clip(&mut self, p: &Pattern, track: usize, name: &str) -> Result<Clip> {
        let t = self.tracks.get_mut(track).context("Choose a track")?;
        let seq = t.sequence().ok().filter(Sequence::percussive);
        let seq = seq.context("Choose a track with drums for this pattern")?;
        let len = Sequence::new(seq.bpm, p.bars).frames();
        let mut clip = t.append_notes(p.played(base(&seq)), len)?;
        let name: String = name.chars().take(MAX_NAME).collect();
        clip.set_cue(|c| c.name = name);
        Ok(clip)
    }
}
