// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip-local scheduling for external instruments and modular voices.
//!
//! Notes without effects, operators or groove are scheduled as written, and
//! built-in instruments play them from the track's rendered audio. All others
//! go through `Live`, which feeds hosted, modular and built-in instruments from
//! the same passes.
//!
//! A built-in instrument there also follows automation of its settings. The
//! older ones take attack and drum decay where a note is struck and the release
//! where its key comes up, wherever an effect has put those. Those of the
//! collection turn their knobs, on every stage alike.
use super::{
    automation::dice::Pass as Throws,
    deck::Ramp,
    modulation::carried::Coming,
    instruments::{last, Act, Host, Program, Shape},
    live::hands::{Move, Moved},
    order::settle,
    *,
};
use session::{
    carried::Carry,
    expression::Lane,
    launcher::{Lap, Round, BLEND},
    notefx::{Act as Said, Aside, Cue, Look, Part, Pass, Plan, Song, Span, Spot, Told},
    sequence::{Alone, Expression, Moving, Second, Sequence, Strike, Tone},
    Clip, MAX_FRAMES,
};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};
pub type Event = (u16, u8, u8);
/// What a held note does at one frame of a block, for whoever plays notes with
/// voices of its own. Pitch is in semitones, pressure from 0 to 1, timbre and
/// pan from -1 to 1, and gain a factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub at: u16,
    pub key: u8,
    pub lane: Lane,
    pub value: f32,
}
/// Frames between two looks at the curves of a note, counted from its attack.
const LOOK: u64 = 64;
/// A note that is held, as far as its curves go.
struct Feel {
    key: u8,
    start: u64,
    glide: u64,
    expression: Expression,
    /// The last value sent of each lane.
    sent: [Option<f32>; 5],
    /// Everything before this frame has been sent.
    since: u64,
    /// It has been looked at. From then on only frames that are counted from
    /// its attack are, wherever a block begins.
    begun: bool,
}
impl Feel {
    /// Add what happens until frame `to` of the block that begins at `base`.
    /// Without `whole`, lanes that have no curve only go to `ends`, if that is
    /// there.
    fn tell(
        &mut self,
        whole: bool,
        base: u64,
        to: u64,
        out: &mut Vec<Touch>,
        mut ends: Option<&mut Vec<Touch>>,
    ) {
        let from = self.since.max(base);
        if to <= from {
            return;
        }
        self.since = to;
        let past = from.saturating_sub(self.start) % LOOK;
        let first = match std::mem::replace(&mut self.begun, true) {
            true if past > 0 => from + LOOK - past,
            _ => from,
        };
        let x = &self.expression;
        for lane in Lane::ALL {
            let out = match &mut ends {
                _ if whole || x.curves.line(lane).is_some() => &mut *out,
                Some(ends) => &mut **ends,
                None => continue,
            };
            let mut at = first;
            while at < to && out.len() < CROWD * 4 {
                let t = at.saturating_sub(self.start) as f64 / self.glide.max(1) as f64;
                let value = lane.plain(x.at(lane, t));
                let step = if lane == Lane::Pitch { 0.01 } else { 0.002 };
                let last = &mut self.sent[lane as usize];
                let rest = lane.plain(lane.rest() as f32);
                // A lane that is going to move is announced with the attack,
                // so that whoever plays it can give the note a channel.
                let news = match *last {
                    None => x.curves.line(lane).is_some() || (value - rest).abs() >= step,
                    Some(last) => (last - value).abs() >= step,
                };
                if news {
                    *last = Some(value);
                    out.push(Touch {
                        at: (at - base) as u16,
                        key: self.key,
                        lane,
                        value,
                    });
                }
                at += LOOK - at.saturating_sub(self.start) % LOOK;
            }
        }
    }
}
/// Tell what a note carries that is struck in this block, and that began `gone`
/// frames ago.
fn bring(all: &mut Vec<Coming>, (at, key): (u16, u8), x: &Expression, gone: u64) {
    if !x.carry.is_empty() && all.len() < all.capacity() {
        let (carry, beats) = (x.carry, 0.);
        all.push(Coming { at, key, carry, gone, beats });
    }
}
/// Whether a note says more than how fast its key comes up.
fn sounds(x: &Expression) -> bool {
    let rest = Expression {
        lift: None,
        carry: Carry::default(),
        ..*x
    };
    rest != Expression::default()
}
/// The controller by which the gate of a pad says that another one chokes it.
pub(super) const CUT: u8 = session::notefx::nest::CUT;
/// Most note events one block may carry to an instrument.
const CROWD: usize = 2048;
/// Voices one pass of a built-in instrument may sound at once.
const VOICES: usize = 512;
/// Movements and controllers that a pass has room for from the start, those that
/// patches send beside notes among them.
const ROOM: usize = 1024;
/// How many of them have modulators of their own ready before they are struck.
const SOLOS: usize = 64;
/// Stages whose modulators are kept ready.
const STAGES: usize = 3;
/// They come and go by their boxes, which are never made anew.
#[allow(clippy::vec_box)]
type Spares<T> = Vec<Box<T>>;

/// What comes after a transition.
pub(super) enum Next<'a> {
    /// A launch, or nothing.
    New,
    /// A round that takes the place of what played, as if it had been there
    /// before, and where that was launched first.
    Joins(&'a Clip, (i64, Round), u64),
    /// The arrangement, which the performance is this far ahead of.
    Back(u64),
}

#[derive(Default)]
pub(super) struct Notes {
    live: Option<Box<Live>>,
    notes: Vec<(u64, u64, u8, u8)>,
    /// What each of them does, if any has a curve or `whole` is set.
    moves: Vec<Expression>,
    held: Vec<(u64, u8)>,
    pub events: Vec<Event>,
    /// What the notes of this block say beyond key and velocity, for patches:
    /// tuning, slides and levels that they are set to without a curve.
    pub tells: Vec<(u8, modular::Touch)>,
    /// Movements of held notes in this block, in time order. An attack comes
    /// ahead of those on its own frame.
    pub touches: Vec<Touch>,
    /// Keys struck in this block whose notes say how fast they come up, with
    /// that and the place of the attack.
    pub lifts: Vec<(u16, u8, u8)>,
    /// Keys that come up in this block after a hand, and how fast.
    pub rises: Vec<(u8, u8)>,
    /// Notes of this block that carry curves for settings of the track.
    pub brings: Vec<Coming>,
    /// Controllers that note effects send in this block: offset, number and
    /// value.
    pub controls: Vec<(u16, u8, u8)>,
    /// Where another pad chokes this one, and where it plays again.
    pub cuts: Vec<(u16, bool)>,
    /// Attacks of this block that belong to notes from before it, as when
    /// playback starts inside a note.
    pub carried: Vec<(u16, u8)>,
    /// Keys struck in this block with their MIDI channels from zero, which note
    /// effects may have set.
    pub channels: Vec<(u8, u8)>,
    feels: Vec<Feel>,
    /// Attacks of this block with their first frame, length and expression.
    struck: Vec<(u16, Feel)>,
    /// Also send the older end points and settings. Plug-ins and patches
    /// have never had them, and older projects sound as they did.
    pub whole: bool,
    /// The same for a device that asks for them, without anyone else getting
    /// them.
    pub ends: Option<Vec<Touch>>,
    base: u64,
    chase: Option<u64>,
    /// Keys that were down when the way of playing changed. The next block goes
    /// on with those whose notes are still there, and lets go of the others.
    loose: Option<Vec<u8>>,
    /// The same while that block is worked out, and who of them goes on.
    kept: Vec<(u8, bool)>,
    /// This block does not follow the last one, and nothing is held any more.
    pub fresh: bool,
    /// How far the performance is ahead of the timeline, on which automation
    /// lies.
    pub shift: u64,
    /// Every note of this block, for a track that takes them, if one does.
    pub told: Option<Vec<Told>>,
}
impl Notes {
    /// Which pass began last, and how many there are. Where one begins or ends,
    /// the thread that mixes ahead makes it or lets it go.
    #[cfg(test)]
    pub fn passes(&self) -> Option<(u32, usize)> {
        self.live.as_ref().map(|l| (l.serial, l.running.len()))
    }
    /// None if the track's rendered audio is all that is needed.
    pub fn prepare(
        s: &Session,
        t: &session::Track,
        hosted: bool,
        sections: Arc<[session::Section]>,
    ) -> Result<Option<Self>> {
        let played = super::live::hands::Open::now() && t.sequence().is_ok();
        let plan = match played {
            true => Some(Plan::always(s, t, sections)?),
            false => Plan::of(s, t, sections),
        };
        if let Some(plan) = plan {
            let crowd = plan.crowd();
            let mut live = Live::new(plan, t, hosted)?;
            if played {
                live.take_hands();
            }
            return Ok(Some(Self {
                live: Some(Box::new(live)),
                ..Self::roomy(crowd)
            }));
        }
        let wanted = hosted
            || t.lane.modular.active()
            || t.lane.modular.reaches()
            || t.lane.sound.follows()
            || modulation::listens(&t.lane)
            || modulation::overheard(s, t.lane.routing.id);
        Ok(wanted.then(|| Self::new(t, s.rate)))
    }
    /// The notes of a track for another one that takes them. Nothing sounds.
    pub fn telling(
        s: &Session,
        t: &session::Track,
        sections: Arc<[session::Section]>,
    ) -> Result<Self> {
        let plan = Plan::always(s, t, sections)?;
        let crowd = plan.crowd();
        Ok(Self {
            live: Some(Box::new(Live::new(plan, t, true)?)),
            told: Some(Vec::with_capacity(CROWD)),
            ..Self::roomy(crowd)
        })
    }
    /// Notes come from elsewhere, too, whatever clips there are.
    pub fn open(&mut self) {
        if let Some(live) = &mut self.live {
            live.open = true;
        }
    }
    /// The strip of a pad of the drum machine, as it stands now, from its left
    /// to its right side.
    pub fn outlet(&self, pad: usize) -> [f32; 2] {
        let live = self.live.as_ref();
        let program = live.and_then(|l| {
            let last = l.stages.last().map(|s| &s.host.program);
            last.map(|p| &**p).or(l.player.program.as_ref())
        });
        program.map_or([1.; 2], |p| p.outlet(pad))
    }
    /// What a pad of the drum machine has played since the last look.
    pub fn look(&mut self, pad: usize) -> Option<(f32, [f32; 2])> {
        let live = self.live.as_mut()?;
        live.looked = true;
        let all = live.stages.iter_mut().map(|s| {
            let pads = s.host.pads.get_or_insert_with(super::within::Pads::new);
            pads.take(pad)
        });
        // Several stages are only there while one takes over from another.
        let all = all.reduce(|a, b| (a.0.max(b.0), [a.1[0] + b.1[0], a.1[1] + b.1[1]]));
        // Before the first note it is still, and told from there on.
        all.or(live.player.program.as_ref().map(|_| Default::default()))
    }
    /// Play a note from elsewhere, on a frame of the block that has begun, from
    /// the receiver at this place on or from the first device.
    pub fn give(&mut self, place: Option<usize>, t: &Told) {
        if let Some(live) = &mut self.live {
            live.give(place, t);
        }
    }
    /// The tick on which a note at this frame would be recorded.
    pub fn tick(&self, frame: u64) -> Option<u64> {
        let open = |r: &&Running| matches!(r.source, Some(Source::Open));
        let run = self.live.as_ref()?.running.iter().find(open)?;
        Some(run.pass.as_ref()?.tick(frame + self.live.as_ref()?.epoch))
    }
    /// What a hand does to the notes that were given, with them or after them.
    pub fn move_hand(&mut self, m: &Moved) {
        let Some(live) = &mut self.live else { return };
        if let Move::Control(cc, value) = m.what {
            return self.control(m.channel, cc, value);
        }
        if live.hands.len() < live.hands.capacity() {
            live.hands.push(*m);
        }
    }
    /// A hand holds something, or did so right before the performance began
    /// anew, so that what sounds must not be cut off by a jump.
    pub fn holds(&self) -> bool {
        let live = self.live.as_ref();
        live.is_some_and(|l| l.wheels.is_some() && (l.carried || !l.downs.is_empty()))
    }
    /// The next frame is played in place of a jump to it, see `Live::move_on`.
    /// The frames before it ended at `was`.
    pub fn move_on(&mut self, was: u64, now: u64) {
        self.flush(now, true);
        if let Some(live) = &mut self.live {
            live.shift = self.shift;
            live.move_on(was, now);
        }
    }
    /// The wheels stand as they do there.
    pub fn take_wheels(&mut self, old: &Self) {
        let old = old.live.as_ref().and_then(|l| l.wheels.as_ref());
        let new = self.live.as_mut().and_then(|l| l.wheels.as_mut());
        if let Some((new, old)) = new.zip(old) {
            **new = **old;
        }
    }
    /// What sounds goes on with the next jump, whether it is held or not.
    pub fn carry(&mut self) {
        self.live.iter_mut().for_each(|l| l.carried = true);
    }
    /// A hand plays into these.
    pub fn by_hand(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.wheels.is_some())
    }
    /// The notes are played here, so the rendered audio must stay silent.
    pub fn live(&self) -> bool {
        self.live.is_some()
    }
    /// Every key that is down now.
    pub fn each_down(&self, f: &mut dyn FnMut(u8)) {
        if let Some(keys) = &self.loose {
            return keys.iter().for_each(|k| f(*k));
        }
        match &self.live {
            Some(live) => (0..128).filter(|k| live.owners[*k as usize].is_some()).for_each(f),
            None => self.held.iter().for_each(|h| f(h.1)),
        }
    }
    /// Whether a built-in instrument plays the notes here, so that its moving
    /// settings have to come along.
    pub fn turns(&self) -> bool {
        self.live.as_ref().is_some_and(|l| !l.hosted)
    }
    /// Let the built-in instrument's settings follow these lines.
    pub fn steer(&mut self, moving: Moving) {
        if let Some(live) = &mut self.live {
            live.steer(moving);
        }
    }
    /// Let the settings of the note effects follow these lines, which are in
    /// the order the plan counts them.
    pub fn dial(&mut self, lines: Vec<automation::Line>) {
        if let Some(live) = &mut self.live {
            live.dials = lines;
        }
    }
    /// How much of what modulators did the note effects may ask for, in frames
    /// from the end of a block back.
    pub fn reach(&self) -> usize {
        let live = self.live.as_ref().filter(|l| !l.dials.is_empty());
        live.map_or(0, |l| (l.late() + l.plan.ahead()) as usize + 3 * BLOCK)
    }
    pub fn visit(&mut self, f: automation::Visit) {
        if let Some(live) = &mut self.live {
            live.dials.iter_mut().for_each(&mut *f);
            live.moving.iter_mut().for_each(|m| m.visit(f));
            // The version that comes with the next block, too.
            if let Some(next) = &mut live.next {
                next.dials.iter_mut().for_each(&mut *f);
                next.moving.iter_mut().for_each(|m| m.visit(f));
            }
        }
    }
    /// Let voices of a built-in instrument follow modulators of their own.
    pub fn sway(&mut self, tide: Option<modulation::run::Voiced>) {
        if let Some(live) = &mut self.live {
            let next = live.next.as_mut().and_then(|l| l.moving.as_mut());
            for m in live.moving.iter_mut().chain(next) {
                m.sway(tide.clone());
            }
            live.furnish();
            if let Some(next) = &mut live.next {
                next.furnish();
            }
        }
    }
    /// Add what a built-in instrument plays from `begin` to `finish`.
    pub fn render(&mut self, dst: &mut [f32]) {
        if let Some(live) = &mut self.live {
            live.render(self.base, dst);
        }
    }
    /// With room for a busy block, which is hard to find while it plays.
    fn roomy(most: usize) -> Self {
        fn room<T>(most: usize) -> Vec<T> {
            Vec::with_capacity(most)
        }
        // What may come up to the most that a block carries, where a release
        // still follows for every key.
        fn crowd<T>(most: usize) -> Vec<T> {
            Vec::with_capacity(most.max(CROWD + 129))
        }
        Self {
            held: room(most),
            events: crowd(most),
            tells: room(most),
            touches: room(most),
            lifts: room(most),
            rises: Vec::with_capacity(128),
            brings: room(most),
            controls: crowd(most),
            cuts: room(most),
            carried: crowd(most),
            channels: crowd(most),
            feels: room(most),
            struck: room(most),
            ..Self::default()
        }
    }
    fn new(t: &session::Track, rate: Rate) -> Self {
        let mut out = Self::roomy(ROOM);
        if let Ok(seq) = t.sequence() {
            let at = |tick| seq.frame_at(tick, t.lane.swing, rate);
            for n in &seq.notes {
                let start = at(n.tick);
                out.notes
                    .push((start, at(n.tick + n.len).max(start + 1), n.key, n.velocity));
                out.moves.push(n.expression);
            }
        }
        out
    }
    /// Whatever comes until `finish` lies in the block from `start` on.
    /// Frames count the performance, over loops and past the arrangement.
    pub fn begin(&mut self, start: u64, jump: bool) {
        self.events.clear();
        self.tells.clear();
        self.touches.clear();
        self.ends.iter_mut().for_each(Vec::clear);
        self.lifts.clear();
        self.brings.clear();
        self.controls.clear();
        self.cuts.clear();
        self.carried.clear();
        self.channels.clear();
        self.struck.clear();
        if jump {
            self.feels.clear();
        }
        (self.base, self.fresh) = (start, jump);
        self.chase = jump.then_some(start);
        let loose = self.loose.take();
        if jump {
            self.held.clear();
        } else if let Some(keys) = loose {
            match &mut self.live {
                Some(live) => live.claim(start, &keys),
                None => self.kept.extend(keys.into_iter().map(|key| (key, false))),
            }
            self.chase = Some(start);
        }
        if let Some(told) = &mut self.told {
            told.clear();
        }
        if let Some(live) = &mut self.live {
            live.shift = self.shift;
            live.begin(start, jump);
        }
    }
    /// Something else is launched at `at`, or the track stops there. Notes end.
    /// Their echoes ring on, unless a round joins in. If what comes next is what
    /// plays already, it just goes on.
    pub fn transition(&mut self, at: u64, next: Next) {
        self.flush(at, true);
        self.chase = Some(at);
        if let Some(live) = &mut self.live {
            live.transition(at, next);
        }
    }
    /// Whether the arrangement plays now, or something launched or nothing.
    /// In the arrangement `shift` is as for `clip`.
    pub fn arranged(&mut self, shift: Option<u64>) {
        if let Some(live) = &mut self.live {
            live.arranged = shift;
        }
    }
    fn flush(&mut self, at: u64, force: bool) {
        self.held.retain(|&(end, key)| {
            if force || end < at {
                self.events
                    .push(((end.min(at).saturating_sub(self.base)) as u16, key, 0));
                false
            } else {
                true
            }
        });
    }
    /// A controller arrives for the patches among the note effects.
    pub fn control(&mut self, channel: u8, cc: u8, value: u8) {
        if let Some(live) = &mut self.live {
            let passes = live.running.iter_mut().filter_map(|r| r.pass.as_mut());
            passes.for_each(|p| p.control(channel, cc, value));
        }
    }
    /// Whether what is held here is held there as well: notes that are played
    /// live settle that by themselves, and so does a change between those and
    /// written ones, see `follow`.
    pub fn alike(&self, old: &Self) -> bool {
        match (&self.live, &old.live) {
            (Some(new), Some(old)) => new.hosted == old.hosted,
            (None, None) => self.notes == old.notes && self.whole == old.whole,
            _ => self.whole == old.whole,
        }
    }
    /// Follow a track whose notes have changed. What sounds now goes on.
    pub fn follow(&mut self, next: Self) {
        match (&mut self.live, next.live) {
            (None, None) => (self.notes, self.moves) = (next.notes, next.moves),
            (Some(live), Some(next)) => live.next = Some(next),
            (now, live) => {
                // Written notes turn into played ones, or the other way round.
                let keys = match now {
                    Some(old) => old.down(),
                    None => self.held.iter().map(|h| h.1).collect(),
                };
                *self = Self {
                    live,
                    notes: next.notes,
                    moves: next.moves,
                    whole: next.whole,
                    ends: next.ends,
                    loose: Some(self.loose.take().unwrap_or(keys)),
                    feels: std::mem::take(&mut self.feels),
                    shift: self.shift,
                    ..Self::default()
                };
            }
        }
    }
    /// Take the notes that came last at once, and not with the next block.
    pub fn settle(&mut self, at: u64) {
        if let Some(live) = &mut self.live {
            if let Some(next) = live.next.take() {
                live.replace(*next, at + live.epoch);
            }
        }
    }
    /// Play an arrangement clip from its source frame `offset` on. `shift` is
    /// how far the performance is ahead of the timeline.
    pub fn clip(&mut self, c: &Clip, start: u64, stop: u64, offset: u64, shift: u64) -> Result<()> {
        if let Some(live) = &mut self.live {
            live.clip(c, start, offset, shift);
            return Ok(());
        }
        self.span((c.offset, c.offset + c.len), start, stop, offset)
    }
    /// Play a launched clip whose notes are played live. The first of `rounds`
    /// sounds at `at`, the others came before it. `since` is where it was
    /// launched first, and the loop that `Song` asks for.
    pub fn play(
        &mut self,
        c: &Clip,
        rounds: impl Iterator<Item = (i64, Round)>,
        at: u64,
        since: (u64, Option<Lap>),
    ) {
        if let Some(live) = &mut self.live {
            live.play(c, rounds, at, since);
        }
    }
    /// Play frames from source frame `offset` on. Notes are held up to the end
    /// of `bounds`, and ones that already sound are struck at its start.
    pub fn span(&mut self, bounds: (u64, u64), start: u64, stop: u64, offset: u64) -> Result<()> {
        let chase = self.chase == Some(start) || offset == bounds.0;
        let first = if chase {
            0
        } else {
            self.notes.partition_point(|n| n.0 < offset)
        };
        for (i, &(on, off, key, velocity)) in self.notes.iter().enumerate().skip(first) {
            if on >= offset + stop - start {
                break;
            }
            if off <= offset {
                continue;
            }
            let frame = start + on.saturating_sub(offset);
            let end = start + (off.min(bounds.1) - offset);
            // It was struck before the way of playing changed, and sounds on.
            let down = self.kept.iter_mut().find(|k| k.0 == key && on < offset);
            if let Some(down) = down {
                down.1 = true;
                self.held.push((end, key));
                continue;
            }
            ensure!(
                self.events.len() < 8192 && self.held.len() < 8192,
                "Too many simultaneous note events"
            );
            let at = (frame - self.base) as u16;
            self.events.push((at, key, velocity));
            self.held.push((end, key));
            if on < offset {
                self.carried.push((at, key));
            }
            let moves = self.moves.get(i).filter(|x| **x != Expression::default());
            if let Some(&expression) = moves {
                if sounds(&expression) {
                    self.tells
                        .push((key, modular::Touch::of(expression, off - on)));
                }
                // It may have begun before this, and even before the first
                // frame of all.
                let gone = offset.saturating_sub(on);
                bring(&mut self.brings, (at, key), &expression, gone);
                let part = gone as f64 / (off - on) as f64;
                let feel = Feel {
                    key,
                    start: frame,
                    glide: off - on - gone,
                    expression: expression.part(part, 1.),
                    sent: [None; 5],
                    since: frame,
                    begun: false,
                };
                self.struck.push((at, feel));
            }
        }
        Ok(())
    }
    pub fn finish(&mut self, end: u64) {
        if let Some(live) = &mut self.live {
            let news = (
                &mut self.struck,
                &mut self.carried,
                &mut self.tells,
                &mut self.channels,
                &mut self.brings,
            );
            live.finish(self.base, end, &mut self.events, news, self.told.as_mut());
            live.aside(self.base, end, &mut self.controls, &mut self.touches);
            self.rises.clear();
            live.follow_hand(self.base, end, &mut self.touches, &mut self.rises);
            if self.controls.iter().any(|c| c.1 == CUT) {
                let cuts = self.controls.iter().filter(|c| c.1 == CUT);
                self.cuts.extend(cuts.map(|c| (c.0, c.2 == 0)));
                // A plug-in is told to be silent before it plays on.
                self.controls.retain_mut(|c| {
                    let own = c.1 == CUT;
                    if own {
                        *c = (c.0, 120, 0);
                    }
                    !own || self.cuts.contains(&(c.0, false))
                });
            }
        } else {
            let over = self.kept.drain(..).filter(|k| !k.1);
            self.events.extend(over.map(|k| (0, k.0, 0)));
            self.flush(end, false);
            self.events
                .sort_unstable_by_key(|&(at, key, v)| (at, v != 0, key));
        }
        self.feel(end);
    }
    /// Follow the curves of the notes that are held in this block.
    fn feel(&mut self, end: u64) {
        if self.feels.is_empty() && self.struck.is_empty() {
            return settle(&mut self.touches, &|t| t.at);
        }
        let (base, whole) = (self.base, self.whole);
        for &(at, key, velocity) in &self.events {
            let now = base + at as u64;
            // The key is let go, or struck again.
            if let Some(i) = self.feels.iter().position(|f| f.key == key) {
                let mut old = self.feels.remove(i);
                old.tell(whole, base, now, &mut self.touches, self.ends.as_mut());
            }
            if velocity > 0 {
                let mine = |s: &(u16, Feel)| (s.0, s.1.key) == (at, key);
                if let Some(i) = self.struck.iter().rposition(mine) {
                    let feel = self.struck.remove(i).1;
                    if let Some(speed) = feel.expression.lift {
                        self.lifts.push((at, key, speed));
                    }
                    self.feels.push(Feel { since: now, ..feel });
                }
            }
        }
        for f in &mut self.feels {
            f.tell(whole, base, end, &mut self.touches, self.ends.as_mut());
        }
        if let Some(ends) = &mut self.ends {
            settle(ends, &|t| t.at);
        }
        self.struck.clear();
        settle(&mut self.touches, &|t| t.at);
    }
}

/// Distance of the clock used below from the performance. A clip that takes
/// over a position may play a round that began before the performance did.
const EPOCH: u64 = 8 * MAX_FRAMES;

struct Voice {
    id: u64,
    channel: u8,
    strike: Strike,
    velocity: u8,
    /// Its release has not come yet.
    held: bool,
    /// Its second oscillator, while the interval moves.
    second: Option<Second>,
    /// Modulators of its own.
    solo: Option<Box<modulation::voices::Solo>>,
}
impl Voice {
    /// What its modulators hear.
    fn struck(&self) -> modulation::kernel::Struck {
        modulation::kernel::Struck {
            key: self.strike.key as f32,
            velocity: self.velocity.min(127) as f32 / 127.,
            seed: session::notefx::hash(self.id, 0) as u32,
            touch: [0.; 2],
            lift: self.strike.feel().0.lift.map(|v| v as f32 / 127.),
            // The older instruments have no stacks.
            slice: [0.; 3],
            stack: [0; 2],
            carry: self.strike.feel().0.carry,
        }
    }
}
/// What a pass was started for, so that it is started only once.
#[derive(Clone, Copy, Debug)]
enum Source {
    /// Part of the arrangement, in the lap that is this far ahead.
    Part(usize, u64),
    /// Start, source frames and number of a round, its groove, and what its
    /// ranges go by if it has any.
    Round(u64, (u64, u64), u32, (bool, u32)),
    /// Whatever comes from elsewhere.
    Open,
    /// The same from before the performance began anew, as long as something of
    /// that is held.
    Left,
}
impl Source {
    /// `start` is on the clock of the passes.
    fn round(c: &Clip, (start, r): (i64, Round), pass: u32) -> Self {
        let start = start as u64;
        let part = (c.offset + r.from, c.offset + r.to);
        Self::Round(start, part, r.cycle, (c.straight, pass))
    }
    fn is(self, other: Self) -> bool {
        match (self, other) {
            (Self::Part(i, a), Self::Part(j, b)) => (i, a) == (j, b),
            (Self::Open, Self::Open) | (Self::Left, Self::Left) => true,
            // Loops that keep a tempo differ by a frame now and then, and are
            // counted from another round after a scene was moved.
            (Self::Round(a, f, i, g), Self::Round(b, k, j, h)) => {
                a.abs_diff(b) <= 1 && f.1.abs_diff(k.1) <= 1 && (f.0, i, g) == (k.0, j, h)
            }
            _ => false,
        }
    }
}
struct Running {
    rate: Rate,
    /// None once it is only fading out.
    pass: Option<Pass>,
    /// None once something else was launched in its place.
    source: Option<Source>,
    /// It plays an earlier version of the notes, whose effects keep the
    /// settings they had last.
    old: bool,
    serial: u32,
    /// The span it began with.
    material: Span,
    player: Arc<Player>,
    /// Where it sounds, for an instrument of the collection.
    stage: Option<u32>,
    /// Without a stage, everything that sounds. Otherwise the keys that are
    /// down, for whoever else listens to the track's notes.
    voices: Vec<Voice>,
    /// Controllers and movements that patches have sent since the last block.
    asides: Vec<Aside>,
    /// Clips that fade or have a level of their own, which the built-in
    /// instruments follow, and what their places are counted from.
    shapes: Vec<Clip>,
    origin: u64,
    /// The frame after its last source frame.
    end: u64,
    /// When all of it falls silent, if that is known before.
    hush: Option<u64>,
    /// Since when it rises or falls, and whether together with another version
    /// of the same notes.
    rise: Option<(u64, bool)>,
    fall: Option<(u64, bool)>,
}
/// Built-in instrument for notes played live.
struct Player {
    rate: Rate,
    seq: Sequence,
    voice: session::Voice,
    source: Vec<f32>,
    /// Plays instead, for an instrument of the collection, with its samples.
    program: Option<Program>,
    bank: session::bank::Bank,
}
impl Player {
    /// Whether both sound the same, apart from the knobs of an instrument of
    /// the collection if `knobs` is set.
    fn same(&self, other: &Self, knobs: bool) -> bool {
        let part = |s: &Sequence| Sequence {
            patch: s.patch.clone().filter(|_| !knobs),
            remotes: Default::default(),
            notes: vec![],
            ..s.clone()
        };
        let mut banks = self.bank.iter().zip(&other.bank);
        self.voice == other.voice
            && self.bank.len() == other.bank.len()
            && banks.all(|(a, b)| Arc::ptr_eq(a, b))
            && part(&self.seq) == part(&other.seq)
    }
    /// Notes count from `place` on the timeline.
    fn tone<'a>(&'a self, moving: Option<&'a Moving>, place: i64) -> Tone<'a> {
        Tone::new(&self.seq, self.voice, &self.source, self.rate).moving(moving, place)
    }
}
/// Voices of one instrument of the collection, which the passes on it share:
/// they steal and choke each other, and glide from one to the next.
///
/// A pass that is joined in the middle gets a stage of its own, with whatever
/// it has struck before. So does everything after a point where all that
/// played fell silent for something else. A printed performance has the same
/// points, so that its voices are shared in the same way.
struct Stage {
    id: u32,
    /// Its first frame on the clock below.
    since: u64,
    /// Its passes had to make way, and nothing else starts here.
    over: bool,
    host: Host,
    /// Up to the end of this block.
    events: Vec<instruments::Event>,
    /// What came before a frame where it is joined.
    past: Option<(u64, Vec<instruments::Event>)>,
}
/// Levels of a pass over one block, where they are not one.
type Levels = Vec<(u32, [[f32; 2]; BLOCK])>;
/// The project's keys by the frame from which they hold, for instruments that
/// follow them. Empty for all others.
type Keys = Arc<[(u64, Option<session::key::Key>)]>;
/// Tell an instrument the key at a frame of the timeline, and return the frame
/// of the next one.
fn tuned(keys: &Keys, p: &mut Program, frame: i64) -> i64 {
    if keys.is_empty() {
        return i64::MAX;
    }
    let i = keys.partition_point(|k| k.0 as i64 <= frame);
    p.tune(i.checked_sub(1).and_then(|i| keys[i].1));
    keys.get(i).map_or(i64::MAX, |k| k.0 as i64)
}
impl Stage {
    /// `place` is where frame zero of the clock lies on the timeline.
    fn render(
        &mut self,
        base: u64,
        out: &mut [[f32; 2]],
        levels: &Levels,
        (moving, tempo): (Option<&Moving>, Option<&Arc<[session::Section]>>),
        keys: &Keys,
        place: i64,
    ) {
        if let Some(map) = tempo {
            self.host.program.pulse(map, place);
        }
        settle(&mut self.events, &instruments::Event::order);
        let mut next = self.events.iter().peekable();
        let mut from = 0;
        while from < out.len() {
            let now = base + from as u64;
            if let Some((at, mut past)) = self.past.take_if(|p| p.0 <= now) {
                settle(&mut past, &instruments::Event::order);
                let turn = |p: &mut Program, at: u64| {
                    if let Some(m) = moving {
                        m.turn_at(p, place + at as i64);
                    }
                    p.keep(at);
                    tuned(keys, p, place + at as i64);
                };
                let turned = moving.is_some() || tempo.is_some() || !keys.is_empty();
                self.host.catch_up(&past, at, turned.then_some(&turn as _));
            }
            let key = tuned(keys, &mut self.host.program, place + now as i64);
            if let Some(m) = moving {
                m.turn(&mut self.host.program, from);
            }
            let kept = self.host.program.keep(now);
            self.host.place(now);
            while let Some(e) = next.next_if(|e| e.at <= now) {
                self.host.event(e);
            }
            let join = self.past.as_ref().map(|p| p.0);
            let to = next.peek().map(|e| e.at).into_iter();
            let to = to.chain(join).chain(kept);
            let to = to
                .map(|at| (at - base) as usize)
                .fold(out.len(), usize::min);
            let to = moving.map_or(to, |m| to.min(m.change(from)));
            let to = to.min(key.saturating_sub(place + base as i64) as usize);
            let level = |tag: u32, i: usize| {
                let mine = levels.iter().find(|l| l.0 == tag);
                mine.map_or([1.; 2], |l| l.1[from + i])
            };
            let shape: Shape = &level;
            let shape = (!levels.is_empty()).then_some(shape);
            self.host.render(&mut out[from..to], shape);
            from = to;
        }
        self.host.program.finish(out);
        let done = self.events.len() - next.count();
        self.events.drain(..done);
    }
    fn idle(&self) -> bool {
        self.events.is_empty() && self.past.is_none() && self.host.sounding() == 0
    }
}
/// The events of one stage.
fn told(stages: &mut [Stage], id: Option<u32>) -> Option<&mut Vec<instruments::Event>> {
    let stage = stages.iter_mut().find(|s| Some(s.id) == id);
    stage.map(|s| &mut s.events)
}
struct Live {
    plan: Plan,
    player: Arc<Player>,
    /// Automated settings of the player.
    moving: Option<Moving>,
    /// Those of the note effects.
    dials: Vec<automation::Line>,
    keys: Keys,
    shift: u64,
    /// How far the clock of the passes is ahead of the performance. Another
    /// part of the performance may begin while notes sound on.
    epoch: u64,
    hosted: bool,
    parts: Vec<Part>,
    /// Finds the parts of a clip by its start on the timeline and the frame
    /// where its source would start.
    index: HashMap<(u64, i64), Vec<usize>>,
    /// The last frame before each part where a stage begins, or zero.
    turns: Vec<u64>,
    /// In order of their first frames. The last one is where new passes go.
    stages: Vec<Stage>,
    running: Vec<Running>,
    serial: u32,
    /// Somebody has looked at single pads, so new stages tell them at once.
    looked: bool,
    /// Frames a finished pass can still be heard.
    reach: u64,
    /// Playback has jumped. Earlier passes may still ring.
    jumped: bool,
    /// How far the performance is ahead of the arrangement, if that plays.
    arranged: Option<u64>,
    /// The last frame where something else took over, and whether that was a
    /// new version of the same notes.
    turned: Option<(u64, bool)>,
    /// What this is replaced by with the next block.
    next: Option<Box<Live>>,
    /// Keys that the version before has left held, for this one to take on.
    loose: Option<[bool; 128]>,
    /// The frame at which these took the place of written ones, whose keys are
    /// the loose ones.
    claims: Option<u64>,
    /// Modulators of notes that are over, for the next ones.
    spares: Spares<modulation::voices::Solo>,
    /// The same for voices of whole stages.
    guides: Spares<modulation::voices::Guide>,
    /// It has a pass that takes notes from elsewhere.
    open: bool,
    /// Notes that a hand holds, and those that it held when the performance
    /// began anew.
    downs: Vec<u64>,
    left: Vec<u64>,
    /// Voices sound on over the next jump even if nothing is held.
    carried: bool,
    /// What a hand does in this block, and where its channels stand.
    hands: Vec<Moved>,
    wheels: Option<Box<[[i16; 3]; session::CHANNELS]>>,
    /// Pass and note that own each key of a hosted instrument.
    owners: [Option<(u32, u64)>; 128],
    cues: Cues,
}
/// Attacks with what their notes do, those that began before, and what notes
/// say to patches.
type News<'a> = (
    &'a mut Vec<(u16, Feel)>,
    &'a mut Vec<(u16, u8)>,
    &'a mut Vec<(u8, modular::Touch)>,
    &'a mut Vec<(u8, u8)>,
    &'a mut Vec<Coming>,
);
/// Frame, attack or release, key, velocity, pass and note.
type Cues = Vec<(u64, bool, u8, u8, u32, u64)>;
/// What a new pass needs to know besides its span.
struct Entry {
    source: Source,
    span: Span,
    /// Its notes stop here, before the end of the span.
    stop: Option<u64>,
    hush: Option<u64>,
    shapes: Vec<Clip>,
    origin: u64,
    rise: Option<(u64, bool)>,
    /// What is held at its end rings on.
    rings: bool,
}
impl Live {
    fn new(plan: Plan, t: &session::Track, hosted: bool) -> Result<Self> {
        let (seq, rate) = (t.sequence()?, plan.rate());
        let source = match seq.sample.filter(|_| !hosted) {
            // A file, which counts as files do.
            Some(x) => t.media.samples(seq.frames(), x.len)?,
            None => vec![],
        };
        let program = match hosted {
            true => None,
            false => seq.program(&t.bank, rate, plan.sections())?,
        };
        let program = program.map(|mut p| {
            p.chain(session::rig::chained(&t.lane));
            p
        });
        let player = Player {
            rate,
            voice: t.lane.voice,
            seq,
            source,
            program,
            bank: t.bank.clone(),
        };
        let ring = match &player.program {
            _ if hosted => 0,
            Some(p) => p.tail(),
            None => player.tone(None, 0).ring(),
        };
        let parts = Plan::parts(&t.laid());
        let mut index = HashMap::new();
        for (i, p) in parts.iter().enumerate().filter(|(_, p)| !p.silent) {
            for c in &p.clips {
                let key = (c.start, c.start as i64 - c.offset as i64);
                index.entry(key).or_insert_with(Vec::new).push(i);
            }
        }
        let keys = match instruments::follows_key(&t.lane) {
            true if !hosted => plan.line(),
            _ => Arc::from([]),
        };
        let crowd = plan.crowd();
        Ok(Self {
            reach: plan.tail()
                + ring
                + if t.lane.all_clips().any(Clip::rings) {
                    plan.longest_note()
                } else {
                    0
                },
            keys,
            open: plan.receives(),
            downs: vec![],
            left: vec![],
            carried: false,
            hands: vec![],
            wheels: None,
            plan,
            player: Arc::new(player),
            moving: None,
            dials: vec![],
            shift: 0,
            epoch: EPOCH,
            hosted,
            turns: Self::turns(&parts),
            parts,
            index,
            stages: vec![],
            running: vec![],
            serial: 0,
            looked: false,
            jumped: false,
            arranged: Some(0),
            turned: None,
            next: None,
            loose: None,
            claims: None,
            spares: Vec::with_capacity(4 * SOLOS),
            guides: vec![],
            owners: [None; 128],
            cues: Vec::with_capacity(crowd.max(2 * VOICES)),
        })
    }
    /// How late note effects hear modulators, which are worked out after the
    /// notes they listen to: a block, and as much as effects look ahead. It is
    /// the same wherever blocks begin.
    fn late(&self) -> u64 {
        BLOCK as u64 + 2 * automation::TICK + self.plan.ahead()
    }
    /// Make what voices need to be moved before the first ones are struck.
    fn furnish(&mut self) {
        if let (Some(m), Some(p)) = (&self.moving, &self.player.program) {
            self.guides.retain(|g| m.serves(g));
            while self.guides.len() < STAGES {
                let Some(g) = m.guide(p, self.epoch as i64) else {
                    break;
                };
                self.guides.push(g);
            }
        }
        let older = self.moving.as_ref().and_then(Moving::older);
        if let Some(older) = older.filter(|_| !self.hosted && self.player.program.is_none()) {
            self.spares.retain(|s| older.serves(s));
            while self.spares.len() < SOLOS {
                self.spares.push(older.solo(Default::default(), None));
            }
        }
    }
    /// Keep what moved the voices of a stage that is over.
    fn strip(guides: &mut Spares<modulation::voices::Guide>, s: &mut Stage) {
        if let Some(g) = s.host.unguided().filter(|_| guides.len() < STAGES) {
            guides.push(g);
        }
    }
    /// Something that gives the voices of a new stage movement of their own.
    fn guide(&mut self, program: &Program) -> Option<Box<modulation::voices::Guide>> {
        let moving = self.moving.as_ref()?;
        while let Some(g) = self.guides.pop() {
            if moving.serves(&g) {
                return Some(g);
            }
        }
        moving.guide(program, self.epoch as i64)
    }
    fn steer(&mut self, moving: Moving) {
        let spots = moving.spots();
        // Nothing plays yet, so nobody else has it.
        if let Some(player) = Arc::get_mut(&mut self.player) {
            player.program.iter_mut().for_each(|p| p.make_room(&spots));
        }
        let ring = match &self.player.program {
            Some(p) => p.longest(&spots),
            None => self.player.tone(Some(&moving), 0).ring(),
        };
        self.reach = self.plan.tail() + ring;
        self.moving = Some(moving);
    }
    /// Where the clock of the passes begins on the timeline.
    fn place(&self) -> i64 {
        -((self.epoch + self.shift) as i64)
    }
    /// Where an arrangement needs new stages: where a part is joined in the
    /// middle, and where the parts before were made to fall silent.
    fn turns(parts: &[Part]) -> Vec<u64> {
        let (mut turn, mut ahead) = (0, BinaryHeap::<Reverse<u64>>::new());
        let mut out = vec![];
        for p in parts {
            if !p.silent {
                while let Some(&Reverse(at)) = ahead.peek().filter(|h| h.0 <= p.begin) {
                    ahead.pop();
                    turn = at.max(turn);
                }
                if p.begin as i64 > p.start {
                    turn = p.begin;
                }
                let hush = p.turn.hush.map(|h| (p.start + h as i64).max(0) as u64);
                ahead.extend(hush.map(Reverse));
            }
            out.push(turn);
        }
        out
    }
    fn begin(&mut self, start: u64, jump: bool) {
        if let Some(next) = self.next.take() {
            self.replace(*next, start + self.epoch);
        }
        if jump {
            self.running.clear();
            for mut s in self.stages.drain(..) {
                Self::strip(&mut self.guides, &mut s);
            }
            self.owners = [None; 128];
            self.loose = None;
            self.claims = None;
            self.turned = None;
            self.jumped = true;
        }
        if self.open && !self.playing(Source::Open) {
            self.enter_open(start + self.epoch);
        }
    }
    /// Begin the pass that takes notes from elsewhere.
    fn enter_open(&mut self, at: u64) {
        self.serial += 1;
        let zero = self.shift + self.epoch;
        let stage = self.stage(Source::Open, at, false);
        self.running.push(Running {
            rate: self.plan.rate(),
            pass: Some(match self.wheels {
                Some(_) => self.plan.by_hand(zero, at),
                None => self.plan.open(zero, at),
            }),
            source: Some(Source::Open),
            old: false,
            serial: self.serial,
            material: Span {
                start: zero,
                from: 0,
                to: 2 * self.plan.rate().most(),
                cycle: 0,
                straight: true,
                song: Song::default(),
                pass: 0,
                spot: Spot::default(),
                grid: self.plan.rate().into(),
            },
            stage,
            player: self.player.clone(),
            voices: Vec::with_capacity(VOICES),
            asides: Vec::with_capacity(ROOM),
            shapes: vec![],
            origin: 0,
            end: u64::MAX / 2,
            hush: None,
            rise: None,
            fall: None,
        });
    }
    fn give(&mut self, place: Option<usize>, t: &Told) {
        let frame = t.frame + self.epoch;
        let left = self.leave_hold(t);
        let source = if left { Source::Left } else { Source::Open };
        let open = |r: &&mut Running| r.source.is_some_and(|s| s.is(source));
        for r in self.running.iter_mut().filter(open) {
            if let Some(pass) = &mut r.pass {
                pass.give(place, &Told { frame, ..*t });
            }
        }
        if left && self.left.is_empty() {
            self.leave(frame + 1);
        }
    }
    /// Go on with another version of the notes. What plays now is started
    /// again in the state it would have here, and both cross over.
    fn replace(&mut self, mut next: Self, at: u64) {
        (next.shift, next.epoch) = (self.shift, self.epoch);
        if let (Some(new), Some(old)) = (&mut next.moving, &mut self.moving) {
            new.follow(old);
        }
        for new in &mut next.dials {
            automation::follow(new, &mut self.dials);
        }
        // Settings that begin to move, or stop, are another way of playing.
        if self.plan.same(&next.plan) && self.moving.is_some() == next.moving.is_some() {
            let same = self.player.same(&next.player, false);
            // Voices go on when only knobs were turned.
            let tuned = !same
                && self.player.same(&next.player, true)
                && match (&next.player.program, self.stages.last_mut()) {
                    (Some(p), Some(last)) => last.host.tune(p),
                    (p, _) => p.is_some(),
                };
            if tuned {
                for s in self.stages.iter_mut().rev().skip(1) {
                    if let Some(p) = &next.player.program {
                        s.host.tune(p);
                    }
                }
                if let Some(p) = &next.player.program {
                    self.guides.iter_mut().for_each(|g| g.tune(p));
                }
                (self.player, self.reach) = (next.player.clone(), next.reach);
            }
            if same || tuned {
                (self.parts, self.index) = (next.parts, next.index);
                (self.dials, self.keys) = (next.dials, next.keys);
                (self.turns, self.moving) = (next.turns, next.moving);
                self.spares = next.spares;
                self.reach = next.reach;
                return;
            }
        }
        next.running = std::mem::take(&mut self.running);
        next.stages = std::mem::take(&mut self.stages);
        (next.serial, next.owners) = (self.serial, self.owners);
        (next.jumped, next.arranged) = (self.jumped, self.arranged);
        if let (Some(new), Some(old)) = (&mut next.wheels, &self.wheels) {
            **new = **old;
        }
        next.looked |= self.looked;
        next.downs = std::mem::take(&mut self.downs);
        next.carried = self.carried;
        let kept = next.keep_hold(self.wheels.is_some() && self.hosted == next.hosted);
        let mut loose = [false; 128];
        for r in &mut next.running {
            r.old = true;
            if kept && matches!(r.source, Some(Source::Left)) {
                continue;
            }
            // Rounds before this one ring on as they were.
            if r.source.take().is_none() || r.end <= at + 1 {
                continue;
            }
            (r.pass, r.fall) = (None, r.fall.or(Some((at, true))));
            if let Some(events) = told(&mut next.stages, r.stage) {
                events.push(r.drop(at));
            }
            for (key, owner) in next.owners.iter_mut().enumerate() {
                if owner.is_some_and(|o| o.0 == r.serial) {
                    (loose[key], *owner) = (true, None);
                }
            }
        }
        next.stages.iter_mut().for_each(|s| s.over = true);
        next.loose = Some(loose);
        next.turned = Some((at, true));
        *self = next;
        if kept && self.left.is_empty() {
            self.leave(at);
        }
    }
    /// Begin where written notes were played until now. What of them is held goes
    /// on. Earlier passes may still ring, as after a jump.
    fn claim(&mut self, at: u64, keys: &[u8]) {
        let mut loose = [false; 128];
        keys.iter().for_each(|k| loose[*k as usize & 127] = true);
        (self.loose, self.jumped) = (Some(loose), true);
        self.claims = Some(at + self.epoch);
    }
    /// Keys an instrument holds now.
    fn down(&self) -> Vec<u8> {
        (0..128)
            .filter(|&k| self.owners[k as usize].is_some())
            .collect()
    }
    fn transition(&mut self, at: u64, next: Next) {
        let at = at + self.epoch;
        let joins = match next {
            Next::Joins(c, r, first) => {
                let pass = Throws::heard(first, self.player.rate).key();
                let (start, r) = r;
                let r = (start + self.epoch as i64, r);
                Some(Source::round(c, r, self.dice(pass)))
            }
            Next::Back(shift) => {
                self.give_back(at, shift + self.epoch);
                None
            }
            Next::New => None,
        };
        let place = self.place();
        let look = looking(&self.dials, (self.epoch, self.late()));
        let look = (!self.dials.is_empty()).then_some(&look as Look);
        for r in &mut self.running {
            let look = look.filter(|_| !r.old);
            let same = |s: Source| match s {
                // What was given back just now. No others are left here.
                Source::Part(..) => matches!(next, Next::Back(_)),
                Source::Open | Source::Left => true,
                s => joins.is_some_and(|j| s.is(j)),
            };
            if r.source.is_some_and(same) {
                continue;
            }
            if r.source.take().is_none() {
                continue;
            }
            if joins.is_some() && r.end > at + 1 {
                let events = told(&mut self.stages, r.stage);
                let player = r.player.clone();
                let tone = player.tone(self.moving.as_ref(), place);
                r.advance(at, &tone, look, Some(&mut self.cues), events);
                r.fade(at, false, &mut self.cues, &mut self.stages);
            } else if let Some(pass) = r.pass.as_mut().filter(|_| r.end > at) {
                pass.close_led(at, look);
            }
        }
        // What starts here has nothing before it.
        self.jumped = false;
        self.turned = Some((at, false));
    }
    /// Launched rounds that the arrangement plays in the same place, too, are
    /// its own from now on.
    fn give_back(&mut self, at: u64, shift: u64) {
        let look = looking(&self.dials, (self.epoch, self.late()));
        let look = (!self.dials.is_empty()).then_some(&look as Look);
        let here = |p: &Part| !p.silent && (p.begin + shift..p.end + shift).contains(&at);
        for (i, p) in self.parts.iter().enumerate().filter(|(_, p)| here(p)) {
            let span = p.span(shift);
            let part = (span.from, span.to);
            let own = (span.straight, self.dice(self.passes(span.pass, shift)));
            let round = Source::Round(span.start, part, span.cycle, own);
            let same = |r: &&mut Running| r.source.is_some_and(|s| s.is(round));
            if let Some(r) = self.running.iter_mut().find(same) {
                r.source = Some(Source::Part(i, shift));
                r.hush = p.turn.hush.map(|h| span.start + h);
                (r.shapes, r.origin) = (p.clips.clone(), shift);
                let end = p.end + shift;
                if let Some(pass) = r.pass.as_mut().filter(|_| end < span.end()) {
                    pass.close_led(end, look.filter(|_| !r.old));
                    r.end = end;
                }
            }
        }
    }
    fn clip(&mut self, c: &Clip, at: u64, offset: u64, shift: u64) {
        let origin = (at - shift) as i64 - offset as i64;
        let mut n = 0;
        while let Some(&i) = (self.index.get(&(c.start, origin))).and_then(|all| all.get(n)) {
            self.start_part(i, at + self.epoch, shift + self.epoch);
            n += 1;
        }
    }
    fn start_part(&mut self, i: usize, at: u64, shift: u64) {
        let (p, source) = (&self.parts[i], Source::Part(i, shift));
        let (mut span, begin, end) = (p.span(shift), p.begin + shift, p.end + shift);
        span.pass = self.passes(span.pass, shift);
        span.spot = span.spot.ahead(shift - self.epoch);
        let hush = p.turn.hush.map(|h| span.start + h);
        let blend = self.plan.rate().long(BLEND);
        if hush.is_some_and(|h| h + blend <= at) || self.playing(source) {
            return;
        }
        // Printed from the middle of a play, it came in over what was there.
        let rise = (begin > span.start).then_some((begin, false));
        let entry = Entry {
            source,
            span,
            stop: Some(end).filter(|&e| e < span.end()),
            hush,
            shapes: p.clips.clone(),
            origin: shift,
            rise,
            rings: p.rings(),
        };
        self.enter(entry, at);
    }
    fn play(
        &mut self,
        c: &Clip,
        rounds: impl Iterator<Item = (i64, Round)>,
        at: u64,
        (first, lap): (u64, Option<Lap>),
    ) {
        let at = at + self.epoch;
        let pass = Throws::heard(first, self.player.rate).key();
        for (i, (began, r)) in rounds.enumerate() {
            let start = (began + self.epoch as i64) as u64;
            let source = Source::round(c, (start as i64, r), self.dice(pass));
            let len = r.to - r.from;
            if i > 0 && start + len + self.reach <= at || self.playing(source) {
                break;
            }
            if i == 0 {
                // Settings of the clip that were changed as it plays.
                let mut old = false;
                for r in &mut self.running {
                    let clip = !matches!(r.source, None | Some(Source::Open | Source::Left));
                    if clip && r.end > at + 1 {
                        r.source = None;
                        r.fade(at, true, &mut self.cues, &mut self.stages);
                        old = true;
                    }
                }
                if old {
                    self.turned = Some((at, true));
                }
            }
            let entry = Entry {
                source,
                span: Span {
                    start,
                    from: c.offset + r.from,
                    to: c.offset + r.to,
                    cycle: r.cycle,
                    straight: c.straight,
                    song: Song::new(began, lap),
                    pass,
                    spot: Spot {
                        song: Song::new(began, lap),
                        ahead: 0,
                    },
                    grid: c.grid,
                },
                stop: None,
                hush: None,
                shapes: vec![Clip {
                    start: 0,
                    offset: c.offset + r.from,
                    len,
                    launch: None,
                    ..c.clone()
                }],
                origin: start,
                rise: None,
                rings: c.rings() && !c.cue().looped,
            };
            self.enter(entry, at);
            if !self.jumped {
                break;
            }
        }
    }
    /// What the ranges of a part go by in the lap that is this far ahead.
    fn passes(&self, own: u32, shift: u64) -> u32 {
        let lap = Throws::heard(shift - self.epoch, self.player.rate);
        Throws::of(own).and(lap).key()
    }
    /// The same, if the notes have any.
    fn dice(&self, pass: u32) -> u32 {
        match self.plan.random() {
            true => pass,
            false => 0,
        }
    }
    fn playing(&self, source: Source) -> bool {
        let mut all = self.running.iter().filter_map(|r| r.source);
        all.any(|s| s.is(source))
    }
    /// The stage for a pass that starts, or is joined, at frame `at`.
    fn stage(&mut self, source: Source, at: u64, begun: bool) -> Option<u32> {
        let player = self.player.clone();
        let program = player.program.as_ref()?;
        // As far as the arrangement goes, this is known beforehand.
        let turn = match source {
            Source::Part(i, shift) if self.turns[i] > 0 => self.turns[i] + shift,
            // After a jump, all rounds of a clip come in together.
            Source::Round(..) if self.jumped => at,
            _ => 0,
        };
        let since = if self.jumped {
            if let Some(s) = self.stages.iter().find(|s| s.since == turn) {
                return Some(s.id);
            }
            turn
        } else {
            let since = if begun { at } else { turn };
            let hushed = |id: u32| {
                let mut all = self.running.iter().filter(|r| r.stage == Some(id));
                all.any(|r| r.hush.is_some_and(|h| h <= at))
            };
            let last = self.stages.last();
            if let Some(s) = last.filter(|s| !s.over && since <= s.since && !hushed(s.id)) {
                return Some(s.id);
            }
            at
        };
        let guide = self.guide(program);
        let place = self.stages.partition_point(|s| s.since <= since);
        let mut host = Host::new(program.clone()).guided(guide);
        host.pads = self.looked.then(super::within::Pads::new);
        let stage = Stage {
            id: self.serial,
            since,
            over: false,
            host,
            events: Vec::with_capacity(self.plan.crowd()),
            past: None,
        };
        self.stages.insert(place, stage);
        Some(self.serial)
    }
    /// Begin a pass, in the state it has at frame `at`.
    fn enter(&mut self, e: Entry, at: u64) {
        let shaped =
            |c: &Clip| c.fade_in.is_some() || c.fade_out.is_some() || !c.level.is_default();
        self.serial += 1;
        let flow = e.shapes.first().and_then(|c| c.flow.as_ref());
        let mut pass = self.plan.pass_over(e.span, flow, e.rings);
        if let Some(stop) = e.stop {
            pass.close(stop);
        }
        let begun = at > e.span.start;
        let taken = self.turned.filter(|t| t.0 == at);
        let stage = self.stage(e.source, at, begun);
        let mute = self.hosted || stage.is_some();
        let mut r = Running {
            rate: self.plan.rate(),
            pass: Some(pass),
            source: Some(e.source),
            old: false,
            serial: self.serial,
            material: e.span,
            stage,
            player: self.player.clone(),
            // Room for a crowded passage, so that nothing grows as it plays.
            voices: Vec::with_capacity(VOICES),
            asides: Vec::with_capacity(ROOM),
            shapes: if e.shapes.iter().any(shaped) {
                e.shapes
            } else {
                vec![]
            },
            origin: e.origin,
            end: e.stop.unwrap_or(e.span.end()),
            hush: e.hush,
            rise: taken.filter(|_| begun).or(e.rise),
            fall: None,
        };
        let player = self.player.clone();
        let tone = player.tone(self.moving.as_ref(), self.place());
        if begun {
            // Forget voices along the way, so a long run stays quick.
            let last = r.hush.map_or(at, |h| h.min(at));
            if let Some(pass) = &mut r.pass {
                pass.catch_up(last);
            }
            let look = looking(&self.dials, (self.epoch, self.late()));
            let look = (!self.dials.is_empty()).then_some(&look as Look);
            let mut to = e.span.start;
            let mut past = vec![];
            while to < last {
                to = (to + r.rate.u64() / 8).min(last);
                r.advance(to, &tone, look, None, Some(&mut past));
                r.settle(at);
                r.voices.retain(|v| v.held || (!mute && v.strike.stop > at));
            }
            let hush = r.hush.take_if(|h| *h <= at);
            past.extend(hush.map(|hush| r.drop(hush)));
            if let Some(s) = self.stages.iter_mut().find(|s| Some(s.id) == stage) {
                s.past.get_or_insert((at, vec![])).1.append(&mut past);
            }
            if let Some(hush) = hush {
                r.fade(hush, false, &mut vec![], &mut []);
            } else {
                // Instruments with voices of their own are told what is held.
                let even = taken.is_some_and(|t| t.1) || self.claims == Some(at);
                let loose = self.loose.as_mut().filter(|_| even);
                self.cues.extend(match loose {
                    Some(keys) => {
                        for v in r.voices.iter().filter(|v| v.held) {
                            let key = v.strike.key as usize & 127;
                            if std::mem::take(&mut keys[key]) {
                                self.owners[key] = Some((r.serial, v.id));
                            }
                        }
                        vec![]
                    }
                    None => {
                        let held = r.voices.iter().filter(|v| v.held);
                        let cue = |v: &Voice| (at, true, v.strike.key, v.velocity, r.serial, v.id);
                        held.map(cue).collect()
                    }
                });
            }
        }
        self.running.push(r);
    }
    fn finish(
        &mut self,
        base: u64,
        end: u64,
        events: &mut Vec<Event>,
        news: News,
        mut tell: Option<&mut Vec<Told>>,
    ) {
        let (struck, carried, tells, channels, brings) = news;
        let epoch = self.epoch;
        let (base, end) = (base + epoch, end + epoch);
        let jumped = std::mem::take(&mut self.jumped);
        if let Some(shift) = self.arranged.filter(|_| jumped) {
            let shift = shift + epoch;
            let past = self.parts.partition_point(|p| p.begin + shift < base);
            for i in 0..past {
                let p = &self.parts[i];
                let over = p.end + shift;
                if !p.silent && over <= base && over + self.reach > base {
                    self.start_part(i, base, shift);
                }
            }
        }
        if let Some(loose) = self.loose.take() {
            let left = (0..128u8).filter(|&k| loose[k as usize]);
            events.extend(left.map(|key| (0, key, 0)));
        }
        let place = self.place();
        let reader = looking(&self.dials, (self.epoch, self.late()));
        let look = (!self.dials.is_empty()).then_some(&reader as Look);
        for r in &mut self.running {
            let look = look.filter(|_| !r.old);
            let hush = r.hush.take_if(|h| *h < end);
            let events = told(&mut self.stages, r.stage);
            let player = r.player.clone();
            let tone = player.tone(self.moving.as_ref(), place);
            let to = hush.unwrap_or(end);
            r.advance(to, &tone, look, Some(&mut self.cues), events);
            if let Some(at) = hush {
                r.fade(at, false, &mut self.cues, &mut self.stages);
            }
        }
        drop(reader);
        // Releases come first, so a key can be struck again.
        self.cues.sort_unstable();
        for (frame, on, key, velocity, serial, id) in self.cues.drain(..) {
            let at = frame.clamp(base, end - 1).saturating_sub(base) as u16;
            if let Some(tell) = tell.as_deref_mut().filter(|t| t.len() < CROWD) {
                let running = self.running.iter().find(|r| r.serial == serial);
                let voice = running.and_then(|r| r.voices.iter().find(|v| v.id == id));
                let (expression, _, glide) =
                    voice.map_or((Expression::default(), 0, 1), |v| v.strike.feel());
                tell.push(Told {
                    frame: base + at as u64 - epoch,
                    id: session::notefx::hash(id, serial as u64),
                    on,
                    key,
                    velocity,
                    channel: voice.map_or(0, |v| v.channel),
                    expression,
                    glide,
                });
            }
            let owner = &mut self.owners[key as usize & 127];
            let me = Some((serial, id));
            if on && events.len() < CROWD {
                // Echoes and repeats share a key with the note they follow.
                if owner.is_some() {
                    events.push((at, key, 0));
                }
                events.push((at, key, velocity));
                *owner = me;
                let running = self.running.iter().find(|r| r.serial == serial);
                let voice = running.and_then(|r| r.voices.iter().find(|v| v.id == id));
                let channel = voice.map_or(0, |v| v.channel);
                channels.push((key, channel));
                if let Some((expression, start, glide)) = voice.map(|v| v.strike.feel()) {
                    if start < frame.max(base) {
                        carried.push((at, key));
                    }
                    if expression != Expression::default() {
                        let gone = frame.max(base).saturating_sub(start);
                        bring(brings, (at, key), &expression, gone);
                        if sounds(&expression) {
                            tells.push((key, modular::Touch::of(expression, glide)));
                        }
                        let feel = Feel {
                            key,
                            start: start.saturating_sub(epoch),
                            glide,
                            expression,
                            sent: [None; 5],
                            since: 0,
                            begun: false,
                        };
                        struck.push((at, feel));
                    }
                }
            } else if !on && *owner == me {
                events.push((at, key, 0));
                *owner = None;
            }
        }
        if self.hosted {
            self.sweep(end);
        }
    }
    /// Hand over what patches have sent besides notes.
    fn aside(
        &mut self,
        base: u64,
        end: u64,
        controls: &mut Vec<(u16, u8, u8)>,
        touches: &mut Vec<Touch>,
    ) {
        let (base, end) = (base + self.epoch, end + self.epoch);
        for r in &mut self.running {
            for a in r.asides.drain(..) {
                let at = (a.frame.clamp(base, end - 1) - base) as u16;
                let e = a.event;
                if e.act == Said::Control && controls.len() < CROWD {
                    controls.push((at, e.key, e.velocity));
                }
                let mine = |o: &Option<(u32, u64)>| *o == Some((r.serial, e.id));
                let key = self.owners.iter().position(mine);
                if let (Some(key), Some((lane, value))) = (key, e.moved()) {
                    if touches.len() < CROWD * 4 {
                        touches.push(Touch {
                            at,
                            key: key as u8,
                            lane,
                            value: lane.plain(value as f32),
                        });
                    }
                }
            }
        }
        settle(controls, &|c| c.0);
    }
    /// Forget voices and passes that are silent from `end` on.
    fn sweep(&mut self, end: u64) {
        for r in &mut self.running {
            let mute = self.hosted || r.stage.is_some();
            let spares = &mut self.spares;
            r.voices.retain_mut(|v| {
                let on = v.held || (!mute && v.strike.stop > end);
                if !on && spares.len() < spares.capacity() {
                    spares.extend(v.solo.take());
                }
                on
            });
        }
        let stages = &self.stages;
        self.running.retain(|r| {
            let gone = |f: (u64, bool)| self.hosted || f.0 + r.rate.long(BLEND) <= end;
            let over = r.source.is_none() || r.end <= end;
            let done = r.pass.as_ref().is_none_or(Pass::done);
            let mut stages = stages.iter().filter(|s| Some(s.id) == r.stage);
            // Its level is needed for as long as any of it sounds.
            stages.any(|s| s.host.rings(r.serial))
                || !r.asides.is_empty()
                || !(r.fall.is_some_and(gone) || over && done && r.voices.is_empty())
        });
        let last = self.stages.last().map(|s| s.id);
        let running = &self.running;
        let guides = &mut self.guides;
        self.stages.retain_mut(|s| {
            let on =
                Some(s.id) == last || !s.idle() || running.iter().any(|r| r.stage == Some(s.id));
            if !on {
                Self::strip(guides, s);
            }
            on
        });
    }
    fn render(&mut self, base: u64, dst: &mut [f32]) {
        let place = self.place();
        if let Some(moving) = &mut self.moving {
            moving.begin(base - self.shift, self.shift, dst.len() / 2);
        }
        let moving = self.moving.as_ref();
        let base = base + self.epoch;
        let tempo = self.plan.winds();
        let mut block = [[0f32; 2]; BLOCK];
        let block = &mut block[..dst.len() / 2];
        for s in &mut self.stages {
            let mut levels = Levels::new();
            for r in self.running.iter().filter(|r| r.stage == Some(s.id)) {
                levels.extend(r.levels(base, block.len()).map(|l| (r.serial, l)));
            }
            block.fill([0.; 2]);
            s.render(base, block, &levels, (moving, tempo), &self.keys, place);
            for (y, x) in dst.chunks_exact_mut(2).zip(&*block) {
                y[0] += x[0];
                y[1] += x[1];
            }
        }
        let own = |r: &&mut Running| r.stage.is_none() && !r.voices.is_empty();
        for r in self.running.iter_mut().filter(own) {
            let player = r.player.clone();
            let tone = player.tone(moving, place);
            block.fill([0.; 2]);
            match moving.and_then(|m| Some((m, m.older()?))) {
                None => {
                    let swayed = moving.is_some_and(Moving::swayed);
                    for v in &mut r.voices {
                        if swayed {
                            let to = base + block.len() as u64;
                            tone.again(&mut v.strike, base, to);
                        }
                        tone.carry(&v.strike, base, block, &mut v.second);
                    }
                }
                Some((m, older)) => {
                    let mut own = Alone::new();
                    let to = base + block.len() as u64;
                    for v in r.voices.iter_mut().filter(|v| v.strike.start < to) {
                        let struck = v.struck();
                        let spares = &mut self.spares;
                        let note = v
                            .solo
                            .get_or_insert_with(|| older.solo(struck, spares.pop()));
                        let ahead = self.epoch as i64;
                        m.alone(note, &mut v.strike, &tone, (base, to), ahead, &mut own);
                        let tone = player.tone(moving, place).alone(&own);
                        tone.carry(&v.strike, base, block, &mut v.second);
                    }
                }
            }
            for (i, (y, x)) in dst.chunks_exact_mut(2).zip(&*block).enumerate() {
                let [left, right] = r.gain(base + i as u64);
                y[0] += tone.bound(x[0]) * left;
                y[1] += tone.bound(x[1]) * right;
            }
        }
        self.sweep(base + dst.len() as u64 / 2);
    }
}
/// Reads the moving settings of note effects on the clock of the passes.
fn looking(
    dials: &[automation::Line],
    (epoch, late): (u64, u64),
) -> impl Fn(usize, u64) -> f32 + '_ {
    move |k, frame| {
        let at = frame as i64 - epoch as i64;
        dials.get(k).map_or(0., |l| l.aim_at(at, late))
    }
}
impl Running {
    fn advance(
        &mut self,
        before: u64,
        tone: &Tone,
        look: Option<Look>,
        mut cues: Option<&mut Cues>,
        mut events: Option<&mut Vec<instruments::Event>>,
    ) {
        let Some(pass) = &mut self.pass else { return };
        let (voices, serial, span) = (&mut self.voices, self.serial, self.material);
        let from = self.asides.len();
        let sink = |cue: Cue| {
            if let Some(events) = events.as_deref_mut() {
                let time = (cue.frame + span.from).saturating_sub(span.start);
                events.push(instruments::Event::of(&cue, serial, time));
                events.extend(instruments::Event::ending(&cue, serial));
            }
            let mut key = cue.key;
            if cue.on {
                if voices.len() == VOICES {
                    // Only voices that have been released can make room.
                    match voices.iter().position(|v| !v.held) {
                        Some(i) => voices.remove(i),
                        None => return,
                    };
                }
                voices.push(Voice {
                    id: cue.id,
                    channel: cue.channel,
                    strike: tone.strike(&cue),
                    velocity: cue.velocity,
                    held: true,
                    second: None,
                    solo: None,
                });
            } else {
                let Some(v) = voices.iter_mut().find(|v| v.held && v.id == cue.id) else {
                    return;
                };
                v.held = false;
                key = v.strike.key;
                tone.release(&mut v.strike, cue.frame);
            }
            if let Some(cues) = cues.as_deref_mut() {
                cues.push((cue.frame, cue.on, key, cue.velocity, serial, cue.id));
            }
        };
        let asides = &mut self.asides;
        pass.led(before, look, sink, |a| asides.push(a));
        // An instrument of the collection moves its own notes.
        for a in &self.asides[from..] {
            if a.event.act == Said::Control && (a.event.key, a.event.velocity) == (CUT, 0) {
                if let Some(events) = events.as_deref_mut() {
                    events.push(instruments::Event {
                        at: a.frame,
                        act: Act::Cut,
                        channel: 0,
                        tag: serial,
                        id: 0,
                    });
                }
                for v in voices.iter_mut() {
                    v.strike.stop = v.strike.stop.min(a.frame + super::rig::Cut::fall(self.rate));
                }
            }
            let Some((lane, value)) = a.event.moved() else {
                continue;
            };
            if let Some(events) = events.as_deref_mut() {
                let curve = instruments::Curve::flat(lane.plain(value as f32));
                events.push(instruments::Event {
                    at: a.frame,
                    act: Act::Shape(lane, curve),
                    channel: a.event.channel,
                    tag: serial,
                    id: a.event.id,
                });
            }
        }
    }
    /// Of what was sent on the way to frame `at` only the last counts.
    fn settle(&mut self, at: u64) {
        let who = |a: &Aside| (a.event.act, a.event.id, a.event.key, a.event.channel);
        let all = std::mem::take(&mut self.asides);
        for a in all {
            let a = Aside { frame: at, ..a };
            match self.asides.iter_mut().find(|b| who(b) == who(&a)) {
                Some(b) => *b = a,
                None => self.asides.push(a),
            }
        }
        let held = |id| self.voices.iter().any(|v| v.held && v.id == id);
        self.asides
            .retain(|a| a.event.act == Said::Control || held(a.event.id));
    }
    /// Fall silent from `at` on, with every tail. Nothing new is played.
    fn fade(&mut self, at: u64, even: bool, cues: &mut Cues, stages: &mut [Stage]) {
        self.pass = None;
        if let Some(s) = stages.iter_mut().find(|s| Some(s.id) == self.stage) {
            s.events.push(self.drop(at));
            s.over = true;
        }
        self.fall = self.fall.or(Some((at, even)));
        for v in self.voices.iter().filter(|v| v.held) {
            cues.push((at, false, v.strike.key, v.velocity, self.serial, v.id));
        }
    }
    /// Ends all of its voices once they have faded.
    fn drop(&self, at: u64) -> instruments::Event {
        instruments::Event {
            at,
            act: Act::Drop((self.rate.long(BLEND) + last(self.rate)) as u32),
            channel: 0,
            tag: self.serial,
            id: 0,
        }
    }
    /// Its gain for a block, unless that is one all the way.
    fn levels(&self, base: u64, len: usize) -> Option<[[f32; 2]; BLOCK]> {
        let rising = self.rise.is_some_and(|r| r.0 + self.rate.long(BLEND) > base);
        (rising || self.fall.is_some() || !self.shapes.is_empty()).then(|| {
            let mut out = [[1.; 2]; BLOCK];
            for (i, x) in out[..len].iter_mut().enumerate() {
                *x = self.gain(base + i as u64);
            }
            out
        })
    }
    /// Hand-overs, and the fades, gain and pan of the clips at a frame. What
    /// rings on after a clip keeps its last level, and nothing does after a
    /// fade out.
    fn gain(&self, at: u64) -> [f32; 2] {
        let mut gain = 1.;
        for (ramp, out) in [(self.rise, false), (self.fall, true)] {
            let Some((since, even)) = ramp else { continue };
            match at.checked_sub(since) {
                // A voice from before the hand-over is already there.
                None if !out => return [0.; 2],
                None => {}
                Some(age) => {
                    let rate = self.rate;
                    gain *= Ramp { age, out, even, rate }.gain(0)
                }
            }
        }
        let at = at - self.origin.min(at);
        let i = self.shapes.partition_point(|c| c.start <= at);
        let Some(c) = self.shapes.get(i.max(1) - 1) else {
            return [gain; 2];
        };
        gain *= if at < c.end() {
            level(c, c.offset + at.saturating_sub(c.start))
        } else if c.fade_out.is_some_and(|f| f.0 < c.offset + c.len) {
            0.
        } else {
            level(c, c.offset + c.len - 1)
        };
        c.level.sides().map(|side| gain * side)
    }
}
/// Without printed hand-overs. Those are for the stored audio.
fn level(c: &Clip, frame: u64) -> f32 {
    if c.silent {
        0.
    } else {
        c.slope(frame)
    }
}

mod hands;

#[cfg(test)]
mod crowd_tests;
#[cfg(test)]
pub(super) mod curve_tests;
#[cfg(test)]
mod guide_tests;
#[cfg(test)]
mod patch_tests;
#[cfg(test)]
mod play_tests;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_gate_edges_seeks_and_launch_cutoff() -> Result<()> {
        let mut n = Notes {
            notes: vec![(3, 72, 46, 50), (72, 300, 46, 61)],
            ..Default::default()
        };
        let c = session::Clip {
            offset: 0,
            len: 198,
            ..Default::default()
        };
        n.begin(0, true);
        n.clip(&c, 0, 72, 0, 0)?;
        n.finish(72);
        assert_eq!(n.events, [(3, 46, 50)]);
        n.begin(72, false);
        n.clip(&c, 72, 120, 72, 0)?;
        n.finish(120);
        assert_eq!(n.events, [(0, 46, 0), (0, 46, 61)]);
        n.begin(100, true);
        n.clip(&c, 100, 118, 100, 0)?;
        n.transition(118, Next::New);
        n.clip(&c, 118, 150, 0, 0)?;
        n.finish(150);
        assert_eq!(n.events, [(0, 46, 61), (18, 46, 0), (21, 46, 50)]);
        Ok(())
    }
}
