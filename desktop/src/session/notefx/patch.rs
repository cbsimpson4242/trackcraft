// SPDX-License-Identifier: GPL-3.0-or-later
//! A modular patch among the note effects. It runs at the sample rate from the
//! first frame of a pass on, so what it does follows from the notes and the
//! place in the clip alone. Every note it sends keeps its frame.
use super::*;
use crate::audio::modular::{self, Move, Patch, Said, Saying, Touch};
use expression::Lane;
use std::collections::VecDeque;

/// How long notes of a patch may go on after its clip.
pub(super) const TAIL: Time = 8 * PPQ_TIME;
/// Seconds that are made up for in full where playback begins inside a clip.
const WARM: f64 = 20.;
/// Frames worked out at once.
const BLOCK: usize = 256;
/// Frames between two looks at how a note moves, as patches take them.
const LOOK: u64 = 64;

/// A checked patch that chains can share.
#[derive(Clone, Debug)]
pub struct Program(Arc<Patch>);
impl Program {
    pub fn new(p: Patch) -> Result<Self> {
        p.check()?;
        Ok(Self(Arc::new(p)))
    }
    pub fn patch(&self) -> &Patch {
        &self.0
    }
    /// Its wavetables, which are no part of what was checked.
    pub fn waves_mut(&mut self, f: &mut dyn FnMut(&mut crate::audio::wavetable::Own)) {
        if self.0.nodes.iter().any(|n| n.waves.is_some()) {
            crate::audio::wavetable::node_waves(Arc::make_mut(&mut self.0), f);
        }
    }
    /// Change a setting of the node at a place. False, and nothing else, if it
    /// is not a value of that setting.
    pub fn set(&mut self, node: usize, param: usize, value: f32) -> bool {
        let known = self.0.nodes.get(node).and_then(|n| {
            let spec = n.kind.info().params.get(param)?;
            n.params.get(param)?;
            Some(spec.accepts(value))
        });
        if known == Some(true) {
            Arc::make_mut(&mut self.0).nodes[node].params[param] = value;
        }
        known == Some(true)
    }
}
impl Default for Program {
    /// Notes pass from one end to the other as they are.
    fn default() -> Self {
        Self(Arc::new(Patch::notes()))
    }
}
impl PartialEq for Program {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}
// A checked patch holds no number that differs from itself.
impl Eq for Program {}
impl Serialize for Program {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}
impl<'de> Deserialize<'de> for Program {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(Patch::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// A note that is not on its key or moves while it sounds, by itself or by
/// what effects before the patch have done to it.
struct Feel {
    key: u8,
    event: Event,
    /// Its first frame.
    since: u64,
    /// What was said last of each lane.
    sent: [Option<f32>; 5],
}
impl Feel {
    /// Where a lane is after so many frames.
    fn at(&self, lane: Lane, frames: u64, pace: &Pace) -> f32 {
        let e = &self.event;
        let time = pace.since(self.since, frames);
        let value = e.expression.at(lane, time / e.glide.max(1) as f64);
        lane.plain(match lane {
            Lane::Pitch => value + e.shade.at(time),
            Lane::Pan => value + e.shade.pan as f32,
            _ => value,
        })
    }
    fn moves(&self, lane: Lane) -> bool {
        let (x, s) = (&self.event.expression, &self.event.shade);
        let bent = (x.cents, x.slide, s.cents, s.from) != (0, 0, 0, 0);
        lane == Lane::Pitch && bent || x.curves.line(lane).is_some()
    }
}
/// Engine time against the frames of a clip, which have a length that is a
/// little different everywhere where the tempo changes.
struct Pace {
    /// Engine time in one frame.
    per: f64,
    /// A frame from which on this holds, and its time.
    from: (f64, f64),
    flow: Option<Flow>,
}
impl Pace {
    fn per(bpm: Bpm, rate: Rate) -> f64 {
        bpm.f64() * PPQ_TIME as f64 / (60. * rate.f64())
    }
    /// The time at a frame, and the frame at a time, between whole ones.
    fn time(&self, frame: f64) -> f64 {
        match &self.flow {
            Some(f) => f.tick(frame) * SUB as f64,
            None => self.from.1 + (frame - self.from.0) * self.per,
        }
    }
    fn frame(&self, at: Time) -> f64 {
        match &self.flow {
            Some(f) => f.place(at as f64 / SUB as f64),
            None => self.from.0 + (at as f64 - self.from.1) / self.per,
        }
    }
    /// Frames of a stretch of time.
    fn long(&self, at: Time, len: Time) -> u64 {
        match &self.flow {
            Some(_) => (self.frame(at + len) - self.frame(at)) as u64,
            None => (len as f64 / self.per) as u64,
        }
    }
    /// Time that has passed so many frames after another one.
    fn since(&self, from: u64, frames: u64) -> f64 {
        match &self.flow {
            Some(_) => self.time((from + frames) as f64) - self.time(from as f64),
            None => frames as f64 * self.per,
        }
    }
}
/// A patch at work.
pub(super) struct Speaker {
    engine: modular::Engine,
    rate: Rate,
    place: u64,
    /// How late notes are when they get here. The patch itself knows nothing
    /// of it: its frames are those of the clip.
    late: Time,
    pace: Pace,
    /// The tempo map of the clip, and the section that plays.
    map: Vec<Section>,
    section: usize,
    /// The frame that comes next, and one before which only keys count.
    frame: u64,
    skip: u64,
    waiting: VecDeque<Event>,
    /// The note that holds each key.
    owners: [Option<u64>; 128],
    /// How long the last note on each key is, if that is known, and how fast
    /// its key comes up.
    lengths: [u32; 128],
    lifts: [Option<u8>; 128],
    /// What effects before the patch did to the pitch and place of the note on
    /// each key, and when it came.
    shades: [(Shade, Time); 128],
    feels: Vec<Feel>,
    /// Movements for the frames that are worked out next.
    moves: Vec<Move>,
    /// Notes that sound, by node and voice.
    sounding: Vec<((u16, u8), u64)>,
    serial: u64,
    /// The frame when the clip ended.
    closed: Option<u64>,
    pcm: Box<[f32; BLOCK * 2]>,
    said: Vec<Said>,
    /// Settings of its modules that move, each with its place among all dials
    /// and what it was last, and the frame of the last look at them.
    dials: Vec<(usize, u16, u8, f32)>,
    looked: Option<u64>,
}
/// Frames between two looks at the dials, counted on the clock of the clip.
const TURN: u64 = 64;
impl Speaker {
    /// None if the patch leaves notes alone.
    pub fn new(p: &Program, place: u64, seed: u64, bpm: Bpm, clock: &Clock) -> Option<Self> {
        let p = p.patch();
        if !p.speaks() {
            return None;
        }
        let rate = clock.rate;
        let mut engine = modular::Engine::speaking(p, bpm, rate).ok()?;
        engine.vary(seed);
        let flow = clock.flow.clone();
        Some(Self {
            engine,
            rate,
            place,
            late: clock.late,
            map: flow.as_ref().map_or(vec![], Flow::own),
            section: usize::MAX,
            pace: Pace {
                per: Pace::per(bpm, rate),
                from: (0., 0.),
                flow,
            },
            frame: 0,
            skip: 0,
            waiting: VecDeque::with_capacity(QUEUE),
            owners: [None; 128],
            lengths: [0; 128],
            lifts: [None; 128],
            shades: [(Shade::default(), 0); 128],
            feels: Vec::with_capacity(128),
            moves: Vec::with_capacity(QUEUE),
            sounding: Vec::with_capacity(HELD),
            serial: 0,
            closed: None,
            pcm: Box::new([0.; BLOCK * 2]),
            said: Vec::with_capacity(QUEUE),
            dials: vec![],
            looked: None,
        })
    }
    /// Let settings of its modules move. The patch is in the device at `at`.
    pub fn moving(mut self, at: usize, moving: &Moving) -> Self {
        let all = moving.0.iter().enumerate().filter(|(_, d)| d.device == at);
        let all = all.filter_map(|(k, d)| match d.what {
            What::Node(node, param) => Some((k, node, param, f32::NAN)),
            What::Setting(_) => None,
        });
        self.dials = all.collect();
        self
    }
    /// Look at the dials for the frames from here on.
    fn turn(&mut self, turn: Reading) {
        let at = self.frame / TURN * TURN;
        if self.looked == Some(at) {
            return;
        }
        let first = self.looked.is_none();
        self.looked = Some(at);
        let time = self.time_of(at);
        for (k, node, param, last) in &mut self.dials {
            let v = turn(*k, time);
            if v != *last {
                *last = v;
                self.engine.dial_to(*node, *param as usize, v, first);
            }
        }
    }
    pub fn start(&mut self, at: Time) {
        self.frame = self.frame_of(at);
    }
    /// Playback goes on from here, so only the last seconds before it count.
    pub fn skip(&mut self, to: Time) {
        let warm = (WARM * self.rate.f64()) as u64;
        self.skip = self.frame_of(to).saturating_sub(warm);
    }
    pub fn dial(&mut self, e: Event) {
        self.engine.control(0, e.channel, e.key, e.velocity);
    }
    pub fn reset(&mut self) {
        self.engine.reset();
        self.waiting.clear();
        self.feels.clear();
        self.moves.clear();
        self.owners = [None; 128];
        self.sounding.clear();
        self.closed = None;
        self.looked = None;
        self.section = usize::MAX;
    }
    /// Go on in the section at this frame. Returns the frame that ends it.
    fn enter(&mut self) -> u64 {
        if self.map.is_empty() {
            return u64::MAX;
        }
        let i = self.map.partition_point(|s| s.frame <= self.frame).max(1) - 1;
        if self.section != i {
            self.section = i;
            self.engine.section(self.map[i]);
        }
        self.map.get(i + 1).map_or(u64::MAX, |s| s.frame)
    }
    pub fn idle(&self) -> bool {
        self.closed.is_some()
            && self.waiting.is_empty()
            && self.sounding.is_empty()
            && !self.engine.sounding()
    }
    /// Go on at another tempo from the next frame on, under live keys.
    pub fn pace(&mut self, bpm: Bpm) {
        let frame = self.frame as f64;
        self.pace.from = (frame, self.pace.time(frame));
        self.pace.per = Pace::per(bpm, self.rate);
        let beats = self.pace.from.1 / PPQ_TIME as f64;
        self.engine.section(Section {
            beats,
            lead: beats,
            frame: self.frame,
            exact: frame,
            bpm,
            to: bpm,
            ..Section::begin(self.rate)
        });
    }
    /// The frame that a time falls on, rounded as `Timing::frame` does.
    fn frame_of(&self, at: Time) -> u64 {
        self.pace.frame(at.max(0)).round().max(0.) as u64
    }
    /// The last time that falls on a frame.
    fn time_of(&self, frame: u64) -> Time {
        let mut t = self.pace.time(frame as f64 + 0.5).ceil() as Time - 1;
        if self.pace.flow.is_some() {
            // Both ways through the map are rounded.
            while t > 0 && self.frame_of(t) > frame {
                t -= 1;
            }
            while self.frame_of(t + 1) <= frame {
                t += 1;
            }
        }
        t
    }

    pub fn run(
        &mut self,
        input: &[Event],
        until: Time,
        out: &mut Vec<Event>,
        turn: Option<Reading>,
    ) {
        for e in input {
            if self.waiting.len() < self.waiting.capacity() {
                let at = e.at - self.late;
                self.waiting.push_back(Event { at, ..*e });
            }
        }
        let mark = out.len();
        self.speak(
            until - self.late,
            out,
            turn.filter(|_| !self.dials.is_empty()),
        );
        for e in &mut out[mark..] {
            e.at += self.late;
        }
    }
    /// The keys of the project, by the time in the clip.
    pub fn keyed(&mut self, keys: &Keys) {
        let keys = keys.iter().map(|k| (self.frame_of(k.0), k.1)).collect();
        self.engine.keyed(keys);
    }
    /// The key of the project from now on, for live keys.
    pub fn hold(&mut self, key: Option<key::Key>) {
        self.engine.hold_key(key);
    }
    fn speak(&mut self, until: Time, out: &mut Vec<Event>, turn: Option<Reading>) {
        while self.time_of(self.frame) < until {
            if let Some(turn) = turn.filter(|_| self.frame >= self.skip) {
                self.turn(turn);
            }
            while let Some(e) = self.waiting.front().copied() {
                if self.frame_of(e.at) > self.frame {
                    break;
                }
                self.waiting.pop_front();
                self.take(e, out);
            }
            // As far as nothing else happens.
            let next = self.waiting.front().map(|e| self.frame_of(e.at));
            let next = next.unwrap_or(u64::MAX);
            if self.frame < self.skip {
                self.frame = next.min(self.skip).max(self.frame + 1);
                continue;
            }
            if self.idle() {
                // Nothing begins any more.
                let to = (self.pace.frame(until).max(0.) as u64).max(self.frame + 1);
                self.frame = next.min(to).max(self.frame + 1);
                continue;
            }
            let end = self.enter();
            let mut n = (next.min(end) - self.frame).min(BLOCK as u64);
            if turn.is_some() {
                n = n.min(TURN - self.frame % TURN);
            }
            while n > 1 && self.time_of(self.frame + n - 1) >= until {
                n = (n / 2).max(1);
            }
            self.feel(self.frame, self.frame + n);
            let pcm = &mut self.pcm[..n as usize * 2];
            pcm.fill(0.);
            self.engine.follow(&self.moves);
            self.moves.clear();
            self.engine.process(pcm, &[], self.frame);
            self.frame += n;
            self.listen(out);
            if let Some(end) = self.closed {
                let most = self.pace.long(self.time_of(end), TAIL);
                if self.frame >= end + most {
                    self.end(out);
                }
            }
        }
    }
    /// How held notes move from one frame to another.
    fn feel(&mut self, from: u64, to: u64) {
        let pace = &self.pace;
        for f in &mut self.feels {
            for lane in Lane::ALL {
                if !f.moves(lane) {
                    continue;
                }
                // At the same frames of the note however time is divided, and
                // at once where playback begins inside it.
                let mut at = match f.sent[lane as usize] {
                    None => from,
                    Some(_) => from + (LOOK - (from - f.since) % LOOK) % LOOK,
                };
                while at < to && self.moves.len() < self.moves.capacity() {
                    let value = f.at(lane, at - f.since, pace);
                    let step = if lane == Lane::Pitch { 0.01 } else { 0.002 };
                    let last = &mut f.sent[lane as usize];
                    if last.is_none_or(|v| (v - value).abs() >= step) {
                        *last = Some(value);
                        self.moves.push(Move {
                            at: (at - from) as u16,
                            key: f.key,
                            lane,
                            value,
                        });
                    }
                    at += LOOK - (at - f.since) % LOOK;
                }
            }
        }
        self.moves.sort_unstable_by_key(|t| (t.at, t.key, t.lane));
    }
    /// Whatever sounds ends here.
    fn end(&mut self, out: &mut Vec<Event>) {
        let at = self.time_of(self.frame - 1);
        out.extend(self.sounding.drain(..).map(|s| Event::off(at, s.1)));
        self.engine.reset();
    }
    fn take(&mut self, e: Event, out: &mut Vec<Event>) {
        let key = e.key & 127;
        match e.act {
            Act::On => {
                let len = self.pace.long(e.at, e.glide as Time);
                let mut touch = Touch::of(e.expression, len);
                touch.pan = (touch.pan + e.shade.pan as f32 / 1000.).clamp(-1., 1.);
                self.engine.touch(key, touch);
                self.engine.channel(key, e.channel);
                self.engine
                    .process(&mut [], &[(0, key, e.velocity)], self.frame);
                self.owners[key as usize] = Some(e.id);
                self.lengths[key as usize] = e.len;
                self.lifts[key as usize] = e.expression.lift;
                self.shades[key as usize] = (e.shade, e.at);
                self.feels.retain(|f| f.key != key);
                let feel = Feel {
                    key,
                    event: e,
                    since: self.frame,
                    sent: [None; 5],
                };
                if Lane::ALL.into_iter().any(|l| feel.moves(l)) {
                    self.feels.push(feel);
                }
            }
            Act::Off => {
                let held = self.owners.iter().position(|o| *o == Some(e.id));
                if let Some(key) = held {
                    self.owners[key] = None;
                    self.feels.retain(|f| f.key as usize != key);
                    self.engine
                        .process(&mut [], &[(0, key as u8, 0)], self.frame);
                }
            }
            Act::Control => self.dial(e),
            Act::Shape => {
                // A note of another patch before this one.
                let held = self.owners.iter().position(|o| *o == Some(e.id));
                if let Some((key, moved)) = held.zip(e.moved()) {
                    let bent = self.feels.iter_mut().find(|f| {
                        let own = f.event.expression.curves.line(Lane::Pitch).is_some();
                        f.key as usize == key && moved.0 == Lane::Pitch && !own
                    });
                    if let Some(f) = bent {
                        // It bends on from there.
                        let x = &mut f.event.expression;
                        (x.cents, x.slide) = (moved.1, 0);
                        return;
                    }
                    let (shade, since) = self.shades[key];
                    let value = shade.join(moved, e.at - since) as f32;
                    if self.moves.len() < self.moves.capacity() {
                        self.moves.push(Move {
                            at: 0,
                            key: key as u8,
                            lane: moved.0,
                            value: moved.0.plain(value),
                        });
                    }
                }
            }
            Act::Close => {
                self.closed = Some(self.frame);
                self.engine.close(self.frame);
                self.listen(out);
                out.push(Event {
                    at: self.time_of(self.frame),
                    ..e
                });
            }
        }
    }
    /// Pass on what the patch has said since the last time.
    fn listen(&mut self, out: &mut Vec<Event>) {
        self.engine.said(&mut self.said);
        for i in 0..self.said.len() {
            let s = self.said[i];
            let at = self.time_of(s.at);
            let who = (s.node, s.slot);
            let mine = self.sounding.iter().position(|x| x.0 == who);
            match s.what {
                Saying::Off => {
                    if let Some(k) = mine {
                        out.push(Event::off(at, self.sounding.remove(k).1));
                    }
                }
                Saying::On {
                    key,
                    velocity,
                    channel,
                    feel,
                    follows,
                } => {
                    if self.sounding.len() == HELD || mine.is_some() {
                        continue;
                    }
                    self.serial += 1;
                    let id = child(
                        self.place,
                        (s.node as u64) << 8 | s.slot as u64,
                        self.serial,
                    );
                    self.sounding.push((who, id));
                    let [cents, pressure, timbre, gain, pan] = feel;
                    let part = |x: f32| (x * 100.).round() as i8;
                    out.push(Event {
                        channel,
                        expression: Expression {
                            cents: cents.round().clamp(-200., 200.) as i16,
                            touch: part(pressure.clamp(0., 1.)),
                            timbre: part(timbre),
                            pan: part(pan),
                            lift: follows.and_then(|k| self.lifts[k as usize & 127]),
                            ..Expression::default()
                        },
                        len: follows.map_or(0, |k| self.lengths[k as usize & 127]),
                        glide: 1,
                        ..Event::on(at, id, key, velocity, 0)
                    });
                    if (gain - 1.).abs() > 0.002 {
                        out.push(shape(at, id, Lane::Gain, gain));
                    }
                }
                Saying::Move { lane, value } => {
                    if let (Some(k), Some(lane)) = (mine, Lane::ALL.get(lane as usize)) {
                        let value = if *lane == Lane::Pitch {
                            value / 100.
                        } else {
                            value
                        };
                        out.push(shape(at, self.sounding[k].1, *lane, value));
                    }
                }
                Saying::Control { channel, cc, value } => {
                    out.push(Event::control(at, channel, cc, value))
                }
            }
        }
    }
}
/// A movement of a note, in semitones or as a share of one.
fn shape(at: Time, id: u64, lane: Lane, value: f32) -> Event {
    let unit = if lane == Lane::Pitch { 100. } else { 1000. };
    Event {
        act: Act::Shape,
        len: lane.fit(value * unit) as i32 as u32,
        ..Event::on(at, id, lane as u8, 0, 0)
    }
}
impl Event {
    /// The lane and value of a movement.
    pub fn moved(&self) -> Option<(Lane, i16)> {
        let lane = Lane::ALL.get(self.key as usize)?;
        (self.act == Act::Shape).then_some((*lane, self.len as i32 as i16))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use modular::{Cable, Kind as Module, Node};

    const FRAME: f64 = 120. * PPQ_TIME as f64 / (60. * RATE as f64);
    fn device(p: Patch) -> Device {
        Device {
            patch: Some(Program::new(p).unwrap()),
            ..Device::new(Kind::Patch)
        }
    }
    fn wire(from: u16, output: u8, to: u16, input: u8) -> Cable {
        Cable {
            from,
            output,
            to,
            input,
            amount: 1.,
        }
    }
    fn sequence(notes: &[(u32, u32, u8, u8)]) -> Sequence {
        let mut s = Sequence::new(120, 2);
        s.notes = notes
            .iter()
            .map(|&(tick, len, key, velocity)| Note {
                tick,
                key,
                len,
                velocity,
                expression: Expression::default(),
                ops: Operators::default(),
            })
            .collect();
        s
    }
    fn plan(chain: Vec<Device>, notes: &[(u32, u32, u8, u8)]) -> Plan {
        let mut seq = sequence(notes);
        seq.fx = Chain(chain);
        let sections: Vec<Section> = vec![Section::default()];
        Plan::new(&seq, 0, Play::default(), sections.into())
    }
    fn span(from: u64, to: u64) -> Span {
        Span {
            start: 1000,
            from,
            to,
            cycle: 0,
            straight: false,
            song: Song::default(),
            pass: 0,
            spot: Default::default(),
            grid: Grid::default(),
        }
    }
    /// Everything a plan says, asked for in steps of so many frames.
    fn all(plan: &Plan, span: Span, step: u64) -> (Vec<Cue>, Vec<Aside>) {
        let mut pass = plan.pass(span);
        let (mut cues, mut asides) = (vec![], vec![]);
        let mut at = span.start;
        while !pass.done() {
            at += step;
            pass.follow(at, |c| cues.push(c), |a| asides.push(a));
            assert!(at < 5_000_000, "never ends");
        }
        (cues, asides)
    }
    fn plain(cues: &[Cue]) -> Vec<(u64, bool, u8, u8)> {
        let mut on = std::collections::HashMap::new();
        cues.iter()
            .map(|c| {
                if c.on {
                    on.insert(c.id, c.key);
                }
                let key = if c.on { c.key } else { on[&c.id] };
                (c.frame, c.on, key, if c.on { c.velocity } else { 0 })
            })
            .collect()
    }
    const TUNE: [(u32, u32, u8, u8); 4] = [
        (0, 100, 60, 100),
        (37, 411, 64, 90),
        (480, 240, 60, 1),
        (1001, 7, 72, 127),
    ];

    #[test]
    fn notes_keep_their_frames() {
        let written = plan(vec![Device::new(Kind::Transpose)], &TUNE);
        let through = plan(vec![device(Patch::notes())], &TUNE);
        let span = span(0, 192_000);
        let want = plain(&all(&written, span, 4096).0);
        assert_eq!(want.len(), 8);
        for step in [64, 1000, 200_000] {
            assert_eq!(plain(&all(&through, span, step).0), want, "steps of {step}");
        }
        // A patch that says nothing leaves them alone, and so does an empty one.
        let quiet = plan(vec![device(Patch::default())], &TUNE);
        assert_eq!(plain(&all(&quiet, span, 4096).0), want);
    }
    #[test]
    fn notes_come_from_nothing_and_end_with_the_clip() {
        // A clock of an eighth of a beat plays one key by itself.
        let mut p = Patch {
            enabled: true,
            ..Patch::default()
        };
        p.add(Node::new(Module::Clock)).unwrap();
        p.add(Node::new(Module::NoteOut)).unwrap();
        p.nodes[0].params[2] = 0.5;
        p.nodes[1].params[2] = 1.;
        p.connect(wire(0, 0, 1, 0)).unwrap();
        let made = plan(vec![device(p)], &[]);
        for step in [333, 48_000] {
            let (cues, _) = all(&made, span(0, 96_000), step);
            let on: Vec<u64> = cues.iter().filter(|c| c.on).map(|c| c.frame).collect();
            let want: Vec<u64> = (0..8).map(|k| 1000 + k * 12_000).collect();
            assert_eq!(on, want);
            let off = cues.iter().filter(|c| !c.on).count();
            assert_eq!(off, 8);
        }
        // Joined in the middle, the same notes are there.
        let (cues, _) = all(&made, span(48_000, 96_000), 500);
        let on: Vec<u64> = cues.iter().filter(|c| c.on).map(|c| c.frame).collect();
        assert_eq!(on, [1000, 13_000, 25_000, 37_000]);
    }
    #[test]
    fn late_notes_ring_on_for_a_while() {
        // An echo 700 ms late, of a note that ends with the clip.
        let mut p = Patch::notes();
        p.add(Node::new(Module::GateDelay)).unwrap();
        p.nodes[2].params = vec![700., 700.];
        p.cables.retain(|c| c.input != 0);
        p.connect(wire(0, 0, 2, 0)).unwrap();
        p.connect(wire(2, 0, 1, 0)).unwrap();
        let late = plan(vec![device(p)], &[(1900, 20, 60, 100)]);
        let (cues, _) = all(&late, span(0, 96_000), 512);
        let shift = 33_600;
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].frame, 1000 + 95_000 + shift);
        assert_eq!(cues[1].frame, 1000 + 96_000 + shift);
        assert!(late.tail() >= shift + 1000);
    }
    #[test]
    fn controllers_and_expression_come_beside_the_notes() {
        let mut p = Patch::notes();
        for kind in [Module::BeatPhase, Module::ControlOut, Module::Constant] {
            p.add(Node::new(kind)).unwrap();
        }
        p.nodes[3].params[0] = 11.;
        p.nodes[4].params[0] = 0.5;
        p.cables.retain(|c| c.input != 6);
        // Gain goes with the beat, timbre stands at a half.
        p.connect(wire(2, 0, 1, 6)).unwrap();
        p.connect(wire(2, 0, 3, 0)).unwrap();
        p.cables.retain(|c| (c.to, c.input) != (1, 5));
        p.connect(wire(4, 0, 1, 5)).unwrap();
        // Behind it, an octave up: what moves stays with its note.
        let up = Device::new(Kind::Transpose).with(1, 1);
        let plan = plan(vec![device(p), up], &[(0, 480, 60, 100)]);
        let (cues, asides) = all(&plan, span(0, 24_000), 700);
        assert_eq!((cues[0].key, cues[0].expression.timbre), (72, 50));
        let mut last = -1;
        let mut count = 0;
        for a in asides.iter().filter(|a| a.event.act == Act::Control) {
            assert_eq!((a.event.key, a.event.channel), (11, 0));
            assert!(a.event.velocity as i32 > last);
            (last, count) = (a.event.velocity as i32, count + 1);
        }
        assert!(count > 100, "{count}");
        let moves: Vec<_> = asides
            .iter()
            .filter_map(|a| Some((a, a.event.moved()?)))
            .collect();
        assert!(moves.len() > 200);
        for (a, (lane, value)) in &moves {
            assert_eq!((*lane, a.event.id), (Lane::Gain, cues[0].id));
            let t = (a.frame - 1000) as f32 / 24_000.;
            assert!((*value as f32 / 1000. - t).abs() < 0.01, "{value} at {t}");
        }
    }
    #[test]
    fn long_ways_are_made_up_for_quickly() {
        let mut seq = sequence(&[(0, 480 * 4 * 299, 60, 100)]);
        (seq.bars, seq.fx) = (300, Chain(vec![device(Patch::notes())]));
        let plan = Plan::new(&seq, 0, Play::default(), vec![Section::default()].into());
        let end = 300 * 96_000;
        let mut pass = plan.pass(span(0, end));
        // Nine minutes in, within a note that began at the start.
        let to = 1000 + 26_000_000;
        pass.catch_up(to);
        let now = std::time::Instant::now();
        let mut held = 0;
        pass.advance(to, |c| held += if c.on { 1 } else { -1 });
        assert_eq!(held, 1);
        println!("nine minutes made up for in {:?}", now.elapsed());
        if !cfg!(debug_assertions) {
            assert!(now.elapsed().as_millis() < 1500, "{:?}", now.elapsed());
        }
        pass.advance(1000 + end, |c| held += if c.on { 1 } else { -1 });
        assert_eq!(held, 0);
    }
    #[test]
    fn live_input_allocates_nothing() {
        let chain = Chain(vec![device(Patch::preset(39))]);
        let mut e = super::super::Engine::new(&chain, 1, 120);
        assert!(e.hears());
        let mut input: Vec<Event> = (0..8)
            .map(|k| {
                Event::on(
                    (k as f64 * 3000. * FRAME) as Time,
                    k + 1,
                    60 + k as u8,
                    90,
                    0,
                )
            })
            .collect();
        input.push(Event::control(input[7].at, 0, 1, 64));
        let mut heard = 0;
        let taken = crate::audio::device_tests::allocations(|| {
            let mut next = 0;
            for k in 1..2000 {
                let until = (k as f64 * 16. * FRAME) as Time;
                let n = input[next..].partition_point(|e| e.at < until);
                let out = e.run(&input[next..next + n], until);
                heard += out.iter().filter(|e| e.act == Act::On).count();
                next += n;
            }
        });
        assert_eq!(taken, 0);
        assert!(heard > 10, "{heard}");
    }
    #[test]
    fn chains_with_a_patch_survive_as_text() {
        let chain = Chain(vec![device(Patch::preset(38)), Device::new(Kind::Echo)]);
        assert!(chain.valid());
        let back = Chain::from_json(&chain.to_json().unwrap()).unwrap();
        assert_eq!(back, chain);
        // Older chains have no word about patches.
        let old = Chain::factory(2).to_json().unwrap();
        assert!(!String::from_utf8(old).unwrap().contains("patch"));
        // A patch that cannot run is refused.
        let text = String::from_utf8(chain.to_json().unwrap()).unwrap();
        let bad = text.replacen("\"voices\": 8", "\"voices\": 99", 1);
        assert!(bad != text && Chain::from_json(bad.as_bytes()).is_err());
        assert!(Chain::from_json(b"[{\"kind\":\"Patch\",\"on\":true,\"values\":[]}]").is_err());
    }
}
