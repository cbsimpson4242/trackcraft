// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip-local scheduling for external instruments and modular voices.
//!
//! Notes without effects, operators or groove are scheduled as written, and
//! built-in instruments play them from the track's rendered audio. All others
//! go through `Live`, which feeds hosted, modular and built-in instruments from
//! the same passes. A built-in instrument there also follows automation of its
//! settings: every note takes its attack and drum decay where it is struck and
//! its release where its key comes up, wherever an effect has put those.
use super::*;
use session::{
    notefx::{Cue, Pass, Plan, Span},
    sequence::{Moving, Second, Sequence, Strike, Tone},
};
use std::collections::HashMap;
pub type Event = (u16, u8, u8);
/// Most note events one block may carry to an instrument.
const CROWD: usize = 2048;
/// Voices one pass of a built-in instrument may sound at once.
const VOICES: usize = 512;

#[derive(Default)]
pub(super) struct Notes {
    live: Option<Box<Live>>,
    notes: Vec<(u64, u64, u8, u8)>,
    held: Vec<(u64, u8)>,
    pub events: Vec<Event>,
    base: u64,
    chase: Option<u64>,
}
impl Notes {
    /// None if the track's rendered audio is all that is needed.
    pub fn prepare(
        s: &Session,
        t: &session::Track,
        hosted: bool,
        sections: Arc<[session::Section]>,
    ) -> Result<Option<Self>> {
        if let Some(plan) = Plan::of(s, t, sections) {
            return Ok(Some(Self {
                live: Some(Box::new(Live::new(plan, t, hosted)?)),
                ..Self::default()
            }));
        }
        Ok((hosted || t.lane.modular.active()).then(|| Self::new(t)))
    }
    /// The notes are played here, so the rendered audio must stay silent.
    pub fn live(&self) -> bool {
        self.live.is_some()
    }
    /// Let the built-in instrument's settings follow these lines. Hands them
    /// back if the notes are not played here.
    pub fn follow(&mut self, tones: [automation::Line; 5]) -> Option<[automation::Line; 5]> {
        let Some(live) = self.live.as_mut().filter(|l| !l.hosted) else {
            return Some(tones);
        };
        live.moving = Some(Moving::new(tones));
        live.reach = live.plan.tail() + live.player.tone(live.moving.as_ref()).ring();
        None
    }
    pub fn visit(&mut self, f: automation::Visit) {
        if let Some(moving) = self.live.as_mut().and_then(|l| l.moving.as_mut()) {
            moving.visit(f);
        }
    }
    /// Add what a built-in instrument plays from `begin` to `finish`.
    pub fn render(&mut self, dst: &mut [f32]) {
        if let Some(live) = &mut self.live {
            live.render(self.base, dst);
        }
    }
    fn new(t: &session::Track) -> Self {
        let mut out = Self::default();
        if let Ok(seq) = t.sequence() {
            let at = |tick| seq.frame(tick, t.lane.swing);
            for n in &seq.notes {
                let start = at(n.tick);
                out.notes
                    .push((start, at(n.tick + n.len).max(start + 1), n.key, n.velocity));
            }
        }
        out
    }
    pub fn begin(&mut self, start: u64, jump: bool) {
        self.events.clear();
        self.base = start;
        self.chase = jump.then_some(start);
        if jump {
            self.held.clear();
            if let Some(live) = &mut self.live {
                live.jump();
            }
        }
    }
    pub fn transition(&mut self, at: u64) {
        self.flush(at, true);
        self.chase = Some(at);
        if let Some(live) = &mut self.live {
            live.close(at);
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
    /// Play `c` between two timeline frames. `launched` is the frame a scene
    /// slot was launched at, for a clip that repeats from there.
    pub fn clip(
        &mut self,
        c: &session::Clip,
        start: u64,
        stop: u64,
        offset: u64,
        launched: Option<u64>,
    ) -> Result<()> {
        if let Some(live) = &mut self.live {
            live.clip(c, start, offset, launched);
            return Ok(());
        }
        let chase = self.chase == Some(start) || offset == c.offset;
        let first = if chase {
            0
        } else {
            self.notes.partition_point(|n| n.0 < offset)
        };
        for &(on, off, key, velocity) in &self.notes[first..] {
            if on >= offset + stop - start {
                break;
            }
            if off <= offset {
                continue;
            }
            let frame = start + on.saturating_sub(offset);
            let end = start + (off.min(c.offset + c.len) - offset);
            ensure!(
                self.events.len() < 8192 && self.held.len() < 8192,
                "Too many simultaneous note events"
            );
            self.events
                .push(((frame - self.base) as u16, key, velocity));
            self.held.push((end, key));
        }
        Ok(())
    }
    pub fn finish(&mut self, end: u64) {
        if let Some(live) = &mut self.live {
            live.finish(self.base, end, &mut self.events);
            return;
        }
        self.flush(end, false);
        self.events
            .sort_unstable_by_key(|&(at, key, v)| (at, v != 0, key));
    }
}

struct Voice {
    id: u64,
    strike: Strike,
    velocity: u8,
    /// Its release has not come yet.
    held: bool,
    /// Its second oscillator, while the interval moves.
    second: Option<Second>,
}
struct Running {
    pass: Pass,
    /// None once something else was launched in its place.
    span: Option<Span>,
    serial: u32,
    voices: Vec<Voice>,
    /// Clips that fade or have a level of their own, which the built-in
    /// instruments follow.
    shapes: Vec<session::Clip>,
}
/// Built-in instrument for notes played live.
struct Player {
    seq: Sequence,
    voice: session::Voice,
    source: Vec<f32>,
}
impl Player {
    /// Notes here count from the start of the timeline.
    fn tone<'a>(&'a self, moving: Option<&'a Moving>) -> Tone<'a> {
        Tone::new(&self.seq, self.voice, &self.source).moving(moving, 0)
    }
}
struct Live {
    plan: Plan,
    player: Player,
    /// Automated settings of the player.
    moving: Option<Moving>,
    hosted: bool,
    spans: Vec<(Span, Vec<session::Clip>)>,
    /// Finds the spans of a clip by its start on the timeline and the frame
    /// where its source would start.
    index: HashMap<(u64, i64), Vec<usize>>,
    running: Vec<Running>,
    serial: u32,
    /// Frames a finished span can still be heard.
    reach: u64,
    /// Playback has jumped. Earlier spans may still ring.
    jumped: bool,
    /// Pass and note that own each key of a hosted instrument.
    owners: [Option<(u32, u64)>; 128],
    cues: Cues,
}
/// Frame, attack or release, key, velocity, pass and note.
type Cues = Vec<(u64, bool, u8, u8, u32, u64)>;
impl Live {
    fn new(plan: Plan, t: &session::Track, hosted: bool) -> Result<Self> {
        let seq = t.sequence()?;
        let source = match seq.sample.filter(|_| !hosted) {
            Some(x) => t.media.samples(seq.frames(), x.len)?,
            None => vec![],
        };
        let ring = if hosted {
            0
        } else {
            Tone::new(&seq, t.lane.voice, &source).ring()
        };
        let spans = Plan::spans(&t.lane.clips);
        let mut index = HashMap::new();
        for (i, (_, clips)) in spans.iter().enumerate() {
            for c in clips {
                let key = (c.start, c.start as i64 - c.offset as i64);
                index.entry(key).or_insert_with(Vec::new).push(i);
            }
        }
        Ok(Self {
            reach: plan.tail() + ring,
            plan,
            player: Player {
                voice: t.lane.voice,
                seq,
                source,
            },
            moving: None,
            hosted,
            spans,
            index,
            running: vec![],
            serial: 0,
            jumped: false,
            owners: [None; 128],
            cues: vec![],
        })
    }
    fn jump(&mut self) {
        self.running.clear();
        self.owners = [None; 128];
        self.jumped = true;
    }
    fn close(&mut self, at: u64) {
        for r in &mut self.running {
            if r.span.take().is_some() {
                r.pass.close(at);
            }
        }
        // What starts here has nothing before it.
        self.jumped = false;
    }
    fn clip(&mut self, c: &session::Clip, at: u64, offset: u64, launched: Option<u64>) {
        let Some(frame) = launched else {
            let origin = at as i64 - offset as i64;
            let all = self.index.get(&(c.start, origin)).cloned();
            for i in all.unwrap_or_default() {
                let span = self.spans[i].0;
                if !self.playing(span) {
                    self.enter(span, self.spans[i].1.clone(), at);
                }
            }
            return;
        };
        self.jumped = false;
        let cycle = (at - frame) / c.len;
        let span = Span {
            start: frame + cycle * c.len,
            from: c.offset,
            to: c.offset + c.len,
            cycle: cycle as u32,
            straight: c.straight,
        };
        if !self.playing(span) {
            let start = span.start;
            self.enter(span, vec![session::Clip { start, ..c.clone() }], at);
        }
    }
    fn playing(&self, span: Span) -> bool {
        self.running.iter().any(|r| r.span == Some(span))
    }
    /// Begin a span, in the state it has at frame `at`.
    fn enter(&mut self, span: Span, clips: Vec<session::Clip>, at: u64) {
        let shaped = |c: &session::Clip| {
            c.fade_in.is_some() || c.fade_out.is_some() || !c.level.is_default()
        };
        self.serial += 1;
        let mut r = Running {
            pass: self.plan.pass(span),
            span: Some(span),
            serial: self.serial,
            voices: vec![],
            shapes: if clips.iter().any(shaped) {
                clips
            } else {
                vec![]
            },
        };
        if at > span.start {
            // Forget voices along the way, so a long run stays quick.
            let mut to = span.start;
            while to < at {
                to = (to + RATE as u64 / 8).min(at);
                r.advance(to, &self.player.tone(self.moving.as_ref()), None);
                r.voices
                    .retain(|v| v.held || (!self.hosted && v.strike.stop > at));
            }
            // Instruments with voices of their own are told what is held here.
            for v in r.voices.iter().filter(|v| v.held) {
                self.cues
                    .push((at, true, v.strike.key, v.velocity, r.serial, v.id));
            }
        }
        self.running.push(r);
    }
    fn finish(&mut self, base: u64, end: u64, events: &mut Vec<Event>) {
        if std::mem::take(&mut self.jumped) {
            let past = self.spans.partition_point(|s| s.0.start < base);
            for i in 0..past {
                let span = self.spans[i].0;
                if span.end() <= base && span.end() + self.reach > base {
                    let clips = self.spans[i].1.clone();
                    self.enter(span, clips, base);
                }
            }
        }
        let tone = self.player.tone(self.moving.as_ref());
        for r in &mut self.running {
            r.advance(end, &tone, Some(&mut self.cues));
        }
        // Releases come first, so a key can be struck again.
        self.cues.sort_unstable();
        for (frame, on, key, velocity, serial, id) in self.cues.drain(..) {
            let at = frame.clamp(base, end - 1).saturating_sub(base) as u16;
            let owner = &mut self.owners[key as usize & 127];
            let me = Some((serial, id));
            if on && events.len() < CROWD {
                // Echoes and repeats share a key with the note they follow.
                if owner.is_some() {
                    events.push((at, key, 0));
                }
                events.push((at, key, velocity));
                *owner = me;
            } else if !on && *owner == me {
                events.push((at, key, 0));
                *owner = None;
            }
        }
        if self.hosted {
            self.sweep(end);
        }
    }
    /// Forget voices and passes that are silent from `end` on.
    fn sweep(&mut self, end: u64) {
        for r in &mut self.running {
            r.voices
                .retain(|v| v.held || (!self.hosted && v.strike.stop > end));
        }
        let over = |r: &Running| r.span.is_none_or(|s| s.end() <= end);
        self.running
            .retain(|r| !(over(r) && r.pass.done() && r.voices.is_empty()));
    }
    fn render(&mut self, base: u64, dst: &mut [f32]) {
        let mut block = [[0f32; 2]; BLOCK];
        let block = &mut block[..dst.len() / 2];
        if let Some(moving) = &mut self.moving {
            moving.begin(base, block.len());
        }
        let tone = self.player.tone(self.moving.as_ref());
        for r in self.running.iter_mut().filter(|r| !r.voices.is_empty()) {
            block.fill([0.; 2]);
            for v in &mut r.voices {
                tone.carry(&v.strike, base, block, &mut v.second);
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
impl Running {
    fn advance(&mut self, before: u64, tone: &Tone, mut cues: Option<&mut Cues>) {
        let (voices, serial) = (&mut self.voices, self.serial);
        self.pass.advance(before, |cue: Cue| {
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
                    strike: tone.strike(&cue),
                    velocity: cue.velocity,
                    held: true,
                    second: None,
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
        });
    }
    /// Fades, gain and pan of the clips at a timeline frame. What rings on
    /// after them keeps their last level, and nothing does after a fade out.
    fn gain(&self, at: u64) -> [f32; 2] {
        let i = self.shapes.partition_point(|c| c.start <= at);
        let Some(c) = self.shapes.get(i.max(1) - 1) else {
            return [1.; 2];
        };
        let gain = if at < c.end() {
            c.gain(c.offset + at.saturating_sub(c.start))
        } else if c.fade_out.is_some() {
            0.
        } else {
            c.gain(c.offset + c.len - 1)
        };
        c.level.sides().map(|side| gain * side)
    }
}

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
        n.clip(&c, 0, 72, 0, None)?;
        n.finish(72);
        assert_eq!(n.events, [(3, 46, 50)]);
        n.begin(72, false);
        n.clip(&c, 72, 120, 72, None)?;
        n.finish(120);
        assert_eq!(n.events, [(0, 46, 0), (0, 46, 61)]);
        n.begin(100, true);
        n.clip(&c, 100, 118, 100, None)?;
        n.transition(118);
        n.clip(&c, 118, 150, 0, None)?;
        n.finish(150);
        assert_eq!(n.events, [(0, 46, 61), (18, 46, 0), (21, 46, 50)]);
        Ok(())
    }
}
