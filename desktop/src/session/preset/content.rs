// SPDX-License-Identifier: GPL-3.0-or-later
//! What a preset holds: devices, a whole track, a clip, the notes of a drum
//! clip, or the shape of a curve.
use super::{
    rack::{similar, Freight},
    wire, *,
};
use crate::audio::{
    automation::{self, Curve, Owner, Point, Shape},
    curves::Drawing,
    instruments::PADS,
    routing::{Key, Output},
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
    /// Nothing but its notes is of interest here.
    Notes(Box<Sequence>),
    Audio(Arc<Media>),
}
#[derive(Clone)]
pub struct ClipSound {
    /// Its places count in the audio or the notes below.
    pub clip: Clip,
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
    /// How long it was, in beats.
    #[serde(default)]
    pub beats: f64,
}
#[derive(Clone)]
pub enum Content {
    Rack(Kind, Box<Rack>),
    Track(Box<TrackSound>),
    Clip(Box<ClipSound>),
    Pattern(Pattern),
    Curve(Drawn),
    Shape(Drawing),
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

fn joined(ranges: &mut [(u64, u64)]) -> Vec<(u64, u64)> {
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
impl ClipSound {
    /// A clip by itself, with as much audio as it needs. Its takes stay behind,
    /// and what it plays of them comes along.
    pub fn of(s: &Session, track: usize, c: &Clip) -> Result<Self> {
        let t = s.tracks.get(track).context("Select a clip")?;
        ensure!(!c.is_blank() && c.len > 0, "Select a clip");
        if let Some(why) = s.played(t).filter(|_| !t.takes_notes()) {
            bail!("Bounce {} first. {why}", t.lane.name);
        }
        let mut rack = s.rack(Owner::Track(track), Which::All)?;
        rack.left.clear();
        let mut clip = c.clone().unprinted();
        clip.takes = None;
        let old = Clip {
            takes: None,
            ..c.clone()
        };
        if let Ok(seq) = t.sequence() {
            let swing = t.lane.swing;
            // Its beats count, at whatever tempos the song has them. A preset
            // has them at one, and lies along the map of the song it goes to.
            let (c, old) = (&c.loose(seq.bpm, swing), old.loose(seq.bpm, swing));
            clip = c.clone().unprinted();
            clip.takes = None;
            let from = seq.tick_at(c.offset, swing).round() as u32;
            let to = seq.tick_at(c.offset + c.len, swing).round() as u32;
            let mut own = Sequence::new(seq.bpm, (to.max(from + 1) - from).div_ceil(BAR));
            own.notes = seq.part(from, to);
            own.tidy();
            clip.offset = 0;
            clip.start = 0;
            clip.len = c.len.min(own.frames());
            (clip.fade_in, clip.fade_out, clip.elastic) = (None, None, None);
            clip.follow(&old, |at| at);
            return Ok(Self {
                clip,
                swing,
                bpm: seq.bpm,
                matter: Matter::Notes(Box::new(own)),
                rack,
            });
        }
        // The frames it plays, those its fades name, and what it was stretched
        // from, so that it can be stretched again.
        let mut used = vec![(c.offset, c.offset + c.len)];
        used.extend([c.fade_in, c.fade_out].into_iter().flatten());
        if let Some(w) = &c.elastic {
            used.push(w.region());
            used.extend(w.cached());
        }
        used.iter_mut().for_each(|r| r.1 = r.1.min(t.media.frames));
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
        let mut reader = t.media.reader()?;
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
        clip.start = 0;
        clip.offset = place(c.offset);
        let pair = |f: Option<(u64, u64)>| f.map(|(a, b)| (place(a), place(b)));
        (clip.fade_in, clip.fade_out) = (pair(c.fade_in), pair(c.fade_out));
        if let Some(w) = &mut clip.elastic {
            w.relocate(place);
        }
        clip.follow(&old, |at| place(c.offset) + at);
        let bpm = s.bpm_at(c.start);
        Ok(Self {
            clip,
            swing: 0,
            bpm,
            matter: Matter::Audio(media),
            rack,
        })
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
        let mut used: Vec<u16> = r.sends.iter().map(|x| x.bus).collect();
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
        if let Key::Track(_) = l.routing.dynamics.key {
            l.routing.dynamics.key = Key::None;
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
        let Matter::Notes(own) = ClipSound::of(s, track, c)?.matter else {
            bail!("Select a clip with notes");
        };
        let notes = own.notes.iter().filter_map(|n| {
            let key = n.key.checked_sub(base)?;
            (usize::from(key) < PADS).then_some(Note { key, ..*n })
        });
        let notes: Vec<Note> = notes.collect();
        ensure!(!notes.is_empty(), "This clip plays no pads");
        Ok(Self {
            bars: own.bars,
            swing: t.lane.swing,
            notes,
        })
    }
    /// The same notes for a kit whose first pad is on this key.
    pub fn played(&self, base: u8) -> Vec<Note> {
        let up = |n: &Note| {
            let key = n.key.checked_add(base).filter(|k| *k < 128)?;
            Some(Note { key, ..*n })
        };
        self.notes.iter().filter_map(up).collect()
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
        Ok(Self {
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
        out.sort_by_key(|p| p.at);
        out.dedup_by_key(|p| p.at);
        out
    }
    fn valid(&self) -> bool {
        let p = &self.points;
        !p.is_empty()
            && p.len() <= 1 << 16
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
        .with_context(|| format!("No {key} in this preset"))?;
    wire::read(v, unknown).with_context(|| format!("Damaged {key} in this preset"))
}

impl Content {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Rack(kind, _) => *kind,
            Self::Track(_) => Kind::Track,
            Self::Clip(_) => Kind::Clip,
            Self::Pattern(_) => Kind::Pattern,
            Self::Curve(_) => Kind::Curve,
            Self::Shape(_) => Kind::Shape,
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
        if let Self::Track(t) = self {
            t.uproot();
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
            Self::Shape(d) => out.picture = picture(d),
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
                out.insert("tempo".into(), serde_json::to_value(c.bpm)?);
                out.insert("swing".into(), c.swing.into());
                match &c.matter {
                    Matter::Audio(m) => {
                        out.insert("audio".into(), freight.add(m).into());
                    }
                    Matter::Notes(s) => {
                        out.insert("bars".into(), s.bars.into());
                        out.insert("notes".into(), serde_json::to_value(&s.notes)?);
                    }
                }
                out
            }
            Self::Pattern(p) => tree(p)?,
            Self::Curve(d) => tree(d)?,
            Self::Shape(d) => tree(d)?,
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
                        ensure!(s.valid(), "Notes of this clip are out of range");
                        let frames = s.frames();
                        (Matter::Notes(Box::new(s)), frames)
                    }
                };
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
                            .all(|(a, b)| a < b && b <= frames)
                        && clip.len <= frames
                        && clip.offset <= frames - clip.len
                        && clip.valid_launch(),
                    "Settings of this clip are out of range"
                );
                Self::Clip(Box::new(ClipSound {
                    clip,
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
    fn lay(&mut self, from: &Track, c: &Clip) -> Result<Clip> {
        if from.takes_notes() || c.elastic.is_none() {
            return self.graft(from, c);
        }
        // All the audio comes along, so that it can be stretched again.
        let whole = Clip {
            len: from.media.frames,
            ..Clip::default()
        };
        let base = self.graft(from, &whole)?.offset;
        let mut clip = c.clone();
        let to = |x: u64| x + base;
        clip.offset = to(c.offset);
        let pair = |f: Option<(u64, u64)>| f.map(|(a, b)| (to(a), to(b)));
        (clip.fade_in, clip.fade_out) = (pair(c.fade_in), pair(c.fade_out));
        clip.follow(c, |at| to(c.offset) + at);
        if let Some(w) = &mut clip.elastic {
            w.delay(base);
        }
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
        let all = transfer::Tracks::alone(new, t.buses.clone());
        let (at, lost) = self.drop_tracks(&all, to, false)?;
        let mut done = Done::default();
        if !t.rack.is_empty() {
            let put = Put::Instead {
                old: Which::All,
                keep: false,
            };
            done = self.put_rack(Owner::Track(at), &t.rack, put)?;
        }
        done.lost
            .extend(lost.iter().map(|b| format!("the send to {b}")));
        Ok((at, done))
    }
    /// A clip from a preset. Its notes keep their beats and follow the tempo of
    /// the song. Audio keeps its own speed and stretching, unless it was made
    /// to last a number of beats: it does so here as well, whatever the tempo
    /// and its changes are at this place. Without a track that can play it, it brings one
    /// along with the devices it had. Returns its track, and its number there
    /// unless it is in a slot.
    pub fn put_clip(&mut self, c: &ClipSound, to: Spot) -> Result<(usize, Option<usize>, Done)> {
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
        let track = match track.filter(|t| self.fits(*t, &from)) {
            Some(t) => t,
            None => {
                ensure!(
                    matches!(to, Spot::Song(..)),
                    "This clip needs a track with {}",
                    match c.matter {
                        Matter::Notes(_) => "notes",
                        Matter::Audio(_) => "audio",
                    }
                );
                let name = match (c.name(), c.rack.names().first()) {
                    ("", Some(name)) => name.clone(),
                    ("", None) => "Clip".into(),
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
        let mut clip = self.tracks[track].lay(&from, &c.clip)?;
        clip.start = at;
        // Curves find the settings they move on this track.
        let known = automation::list(self, Owner::Track(track));
        let mut curves: Vec<Curve> = vec![];
        for mut x in std::mem::take(&mut clip.curves) {
            let there = match fresh {
                true => done.param(&x.param),
                false => known.iter().find(|k| similar(&x.param, k)).cloned(),
            };
            match there {
                Some(p) => x.param = p,
                None => done.lost.push(format!("the curve of {}", x.label)),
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
                self.refit_here(track, at)?;
                Some(at)
            }
            Spot::Slot(_, slot) => {
                // It is worked on as if it lay in the arrangement.
                self.tracks[track].lane.clips.push(clip);
                let done = self.refit_here(track, self.tracks[track].lane.clips.len() - 1);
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
