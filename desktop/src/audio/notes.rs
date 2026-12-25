// SPDX-License-Identifier: GPL-3.0-or-later
//! Clip-local scheduling for external instruments and modular voices.
//!
//! Notes without effects, operators or groove are scheduled as written, and
//! built-in instruments play them from the track's rendered audio. All others
//! go through `Live`, which feeds hosted, modular and built-in instruments from
//! the same passes.
use super::{instruments::Host, *};
use session::{
    notefx::{Cue, Pass, Plan, Span},
    sequence::{read_frames, Sequence, Strike, Tone},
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
}
struct Running {
    pass: Pass,
    /// None once something else was launched in its place.
    span: Option<Span>,
    /// The span it began with.
    material: Span,
    serial: u32,
    voices: Vec<Voice>,
    /// Clips with fades, which the built-in instruments follow.
    fades: Vec<session::Clip>,
}
/// Built-in instrument for notes played live.
struct Player {
    seq: Sequence,
    voice: session::Voice,
    source: Vec<f32>,
    /// Plays instead, for an instrument of the collection.
    host: Option<Host>,
    /// Its events up to the end of this block.
    events: Vec<instruments::Event>,
}
struct Live {
    plan: Plan,
    player: Player,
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
            Some(x) => read_frames(&t.media.path, seq.frames(), x.len)?,
            None => vec![],
        };
        let host = match hosted {
            true => None,
            false => seq.program(&t.bank)?.map(Host::new),
        };
        let ring = if hosted {
            0
        } else if let Some(host) = &host {
            host.program.tail()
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
                host,
                events: vec![],
            },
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
        self.player.events.clear();
        if let Some(host) = &mut self.player.host {
            host.reset();
        }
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
        let faded = |c: &session::Clip| c.fade_in.is_some() || c.fade_out.is_some();
        self.serial += 1;
        let mut r = Running {
            pass: self.plan.pass(span),
            span: Some(span),
            material: span,
            serial: self.serial,
            voices: vec![],
            fades: if clips.iter().any(faded) {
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
                r.advance(to, &mut self.player, None);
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
        for r in &mut self.running {
            r.advance(end, &mut self.player, Some(&mut self.cues));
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
        let host = &self.player.host;
        let rings = |r: &Running| host.as_ref().is_some_and(|h| h.rings(r.serial));
        for r in &mut self.running {
            r.voices
                .retain(|v| v.held || (!self.hosted && v.strike.stop > end));
        }
        let over = |r: &Running| r.span.is_none_or(|s| s.end() <= end);
        self.running
            .retain(|r| !(over(r) && r.pass.done() && r.voices.is_empty()) || rings(r));
    }
    fn render(&mut self, base: u64, dst: &mut [f32]) {
        let mut block = [[0f32; 2]; BLOCK];
        let block = &mut block[..dst.len() / 2];
        if self.player.host.is_some() {
            block.fill([0.; 2]);
            self.host(base, block);
            for (y, x) in dst.chunks_exact_mut(2).zip(&*block) {
                y[0] += x[0];
                y[1] += x[1];
            }
            return self.sweep(base + dst.len() as u64 / 2);
        }
        let p = &self.player;
        let tone = Tone::new(&p.seq, p.voice, &p.source);
        for r in self.running.iter().filter(|r| !r.voices.is_empty()) {
            block.fill([0.; 2]);
            for v in &r.voices {
                tone.add(&v.strike, base, block);
            }
            for (i, (y, x)) in dst.chunks_exact_mut(2).zip(&*block).enumerate() {
                let gain = r.gain(base + i as u64);
                y[0] += x[0].tanh() * gain;
                y[1] += x[1].tanh() * gain;
            }
        }
        self.sweep(base + dst.len() as u64 / 2);
    }
    /// Play the collected events up to the end of this block.
    fn host(&mut self, base: u64, out: &mut [[f32; 2]]) {
        let Player { host, events, .. } = &mut self.player;
        let Some(host) = host else { return };
        events.sort_by_key(instruments::Event::order);
        let past = events.partition_point(|e| e.at < base);
        if past > 0 {
            host.chase(&events[..past], base);
        }
        let running = &self.running;
        let mut from = 0;
        let mut next = events[past..].iter().peekable();
        while from < out.len() {
            while let Some(e) = next.next_if(|e| e.at <= base + from as u64) {
                host.event(e);
            }
            let to = next.peek().map_or(out.len(), |e| (e.at - base) as usize);
            let to = to.min(out.len());
            let fade = |tag: u32, i: usize| {
                let mine = running.iter().find(|r| r.serial == tag);
                mine.map_or(1., |r| r.gain(base + (from + i) as u64))
            };
            let faded = running.iter().any(|r| !r.fades.is_empty());
            let shape: &dyn Fn(u32, usize) -> f32 = &fade;
            host.render(&mut out[from..to], faded.then_some(shape));
            from = to;
        }
        host.program.finish(out);
        // What starts on the first frame of the next block waits for it.
        let done = events.len() - next.count();
        events.drain(..done);
    }
}
impl Running {
    fn advance(&mut self, before: u64, p: &mut Player, mut cues: Option<&mut Cues>) {
        if p.host.is_some() {
            let (serial, span) = (self.serial, self.material);
            return self.pass.advance(before, |cue: Cue| {
                let time = (cue.frame + span.from).saturating_sub(span.start);
                p.events
                    .push(instruments::Event::of(&cue, serial, time));
            });
        }
        let tone = Tone::new(&p.seq, p.voice, &p.source);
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
    /// Clip fades at a timeline frame. Nothing rings on after a fade out.
    fn gain(&self, at: u64) -> f32 {
        let i = self.fades.partition_point(|c| c.start <= at);
        match self.fades.get(i.max(1) - 1) {
            Some(c) if at < c.end() => c.gain(c.offset + at.saturating_sub(c.start)),
            Some(c) if c.fade_out.is_some() => 0.,
            _ => 1.,
        }
    }
}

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
