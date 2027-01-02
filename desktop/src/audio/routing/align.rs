// SPDX-License-Identifier: GPL-3.0-or-later
//! Delay compensation where signals meet.
//!
//! A track reads its media further ahead by the latency of its own devices,
//! so on its own it is never late. A bus cannot look ahead, and neither can a
//! track whose devices listen to another channel: it waits a block for its
//! key. Whatever is mixed with such a signal waits as long, every bus input,
//! send, key and stem by the difference it needs. The finished mix is then a
//! few blocks behind the cursor. `Graph::block` runs those ahead at the start
//! and to their end after the song, so nothing outside sees the delay.
use super::{Node, Out, Router, Spans, BLOCK, MAX_GAIN};
use crate::audio::{sound::Wait, Frame, Graph, Raw, Source};
use anyhow::Result;
use trackcraft_native::transport::Transport;

/// The waits around one node, all empty while nothing has a latency.
#[derive(Default)]
pub(super) struct Waits {
    /// Before anything else, for a key that is later than the node itself.
    pub early: [Wait; 2],
    /// For what is taken ahead of the devices, which is that much earlier.
    pub raw: Wait,
    /// The same for each signal that layers of its instrument send.
    pub spouts: Vec<Wait>,
    /// Towards the output and each send.
    pub out: Wait,
    pub sends: Vec<Wait>,
    /// For the sidechain key of the dynamics, and that of the devices.
    pub key: Wait,
    pub hear: Wait,
    /// For the key of the dynamics of a bus behind devices of its own, and how
    /// far that is heard.
    pub given: [Wait; 2],
    /// The same for each plug-in that listens on its own.
    pub ears: Vec<Wait>,
    /// What stems and the master read, in step with everything else.
    pub stem: Wait,
    pub printed: Vec<f32>,
    /// For the cue, which joins the finished mix.
    pub cue: Wait,
    /// How late the signal behind the fader is.
    pub own: usize,
}

impl Waits {
    /// Every wait beside the one that it takes the place of, and how many frames
    /// more than before are run ahead of what comes out of it. `more` are those
    /// of the whole mix, which only its last waits are behind.
    fn pairs(
        &mut self,
        old: &mut Self,
        more: usize,
        f: &mut dyn FnMut(&mut Wait, &mut Wait, usize),
    ) {
        let ([a, b], [c, d]) = (&mut old.early, &mut self.early);
        let within = [
            (c, a),
            (d, b),
            (&mut self.raw, &mut old.raw),
            (&mut self.out, &mut old.out),
            (&mut self.key, &mut old.key),
            (&mut self.hear, &mut old.hear),
        ];
        let within = within.into_iter();
        let within = within.chain(self.sends.iter_mut().zip(&mut old.sends));
        let within = within.chain(self.given.iter_mut().zip(&mut old.given));
        let within = within.chain(self.ears.iter_mut().zip(&mut old.ears));
        let within = within.chain(self.spouts.iter_mut().zip(&mut old.spouts));
        within.for_each(|(new, old)| f(new, old, 0));
        f(&mut self.stem, &mut old.stem, more);
        f(&mut self.cue, &mut old.cue, more);
    }
    /// Take over what is under way.
    pub fn adopt(&mut self, old: &mut Self, more: usize) {
        self.pairs(old, more, &mut |new, old, more| new.adopt(old, more));
    }
    /// End softly wherever the sound will leap. True if it does anywhere.
    pub fn finish(&mut self, new: &mut Self, more: usize) -> bool {
        let mut any = false;
        new.pairs(self, more, &mut |new, old, more| {
            if new.leaps(old, more) {
                old.finish();
                any = true;
            }
        });
        any
    }
}

/// What a track's own processing asks for.
struct Needs {
    /// Devices that use the sidechain key.
    listens: bool,
    /// A patch ahead of them that hears another track, which is not read ahead
    /// for it.
    tied: bool,
    /// Latency of the sound devices, and of a hosted effect behind them.
    rack: usize,
    effect: usize,
    /// Its sound comes from another track, which has it a block earlier.
    fed: bool,
    /// Plug-ins among them listen by themselves.
    ears: bool,
    /// How late the chains of its container are. See `Source::tardy`.
    inner: Option<(Option<usize>, usize)>,
}

impl Needs {
    /// Whether any key that is there is listened to.
    fn hears(&self, key: bool, ear: bool) -> bool {
        self.listens && key || ear || key && matches!(self.inner, Some((Some(_), _)))
    }
    /// How late the container gives its sound while keys are `base` late.
    fn late(&self, base: usize) -> usize {
        let (waits, tied) = self.inner.unwrap_or_default();
        waits.map_or(0, |a| base + a).max(tied)
    }
}
impl Router {
    /// Set up every wait for these tracks and hold those back that need it.
    /// The mix gets at least `lead` frames behind the cursor, so that it can
    /// take the place of one that already is.
    pub fn line_up(&mut self, sources: &mut [Source], lead: usize) -> Ahead {
        let needs = |s: &Source| Needs {
            listens: s.rack.listens(),
            tied: s.tied() && s.rack.latency() > 0 || s.tardy().1 > 0 || s.prompts(),
            fed: s.feed.is_some(),
            rack: s.rack.latency() + s.lag(),
            effect: s.behind(),
            ears: s.rack.eared(),
            inner: s.rig.is_some().then(|| s.tardy()),
        };
        let holds = self.align(&sources.iter().map(needs).collect::<Vec<_>>(), lead);
        for (source, hold) in sources.iter_mut().zip(holds) {
            source.line_inner(hold.map_or(0, |h| h.1));
            let hold = hold.map(|h| h.0);
            // One that is fed is late by itself, and only waits for more.
            let fed = if source.feed.is_some() { BLOCK } else { 0 };
            source.rack.hold(hold.unwrap_or(0).saturating_sub(fed));
            source.rack.tie(hold.is_some());
        }
        for (n, s) in self.nodes.iter_mut().zip(&mut *sources) {
            if !n.raw.is_empty() {
                s.raw = Some(Raw::new(s.rack.delay() + s.behind()));
                n.waits.raw = Wait::new(n.waits.early[0].frames());
            }
            if n.given.is_some() {
                s.give_key();
            }
            s.open_spouts();
        }
        Ahead {
            lead: self.lead,
            missing: self.lead,
            past: 0,
        }
    }
    /// Give tracks whose devices listen the key for their next block.
    pub fn pass_keys(&mut self, sources: &mut [Source], frames: usize) {
        for (i, source) in sources.iter_mut().enumerate() {
            let n = &self.nodes[i];
            if let Some(k) = n.links.key.filter(|_| source.listens()) {
                let key = &self.nodes[k];
                let key = if n.dynamics.pre { &key.pre } else { &key.post };
                self.desk.scratch[..frames * 2].copy_from_slice(&key[..frames * 2]);
                // Only for a plug-in beside them with a key that is later.
                let wait = &mut self.nodes[i].waits.hear;
                wait.run(&mut self.desk.scratch[..frames * 2]);
                source.hear_key(None, &self.desk.scratch[..frames * 2]);
            }
        }
    }
    /// The same for the plug-ins of tracks, each with a key of its own.
    pub fn pass_ears(&mut self, sources: &mut [Source], frames: usize) {
        for (i, source) in sources.iter_mut().enumerate() {
            for e in 0..self.nodes[i].links.ears.len() {
                let (ear, k) = self.nodes[i].links.ears[e];
                let key = self.nodes[k].heard(ear);
                let heard = &mut self.desk.scratch[..frames * 2];
                heard.copy_from_slice(&key[..frames * 2]);
                if let Some(wait) = self.nodes[i].waits.ears.get_mut(e) {
                    wait.run(heard);
                }
                source.hear_key(Some(ear), heard);
            }
        }
    }
    /// Work out every wait. Returns how many frames each track's devices have
    /// to be held back for their key, and by how much a key is late in all.
    fn align(&mut self, tracks: &[Needs], ahead: usize) -> Vec<Option<(usize, usize)>> {
        let mut holds = vec![None; tracks.len()];
        // How late each node takes its input and gives its output.
        let mut input = vec![0usize; self.nodes.len()];
        let mut output = vec![0usize; self.nodes.len()];
        for (n, input) in self.nodes.iter().zip(&mut input).skip(self.tracks) {
            let known = self.floor.iter().find(|f| f.0 == n.id);
            *input = known.map_or(0, |f| f.1);
        }
        let mut last = None;
        for &i in &self.order {
            if let Some(j) = last.replace(i) {
                self.pass_on(j, output[j], &mut input);
            }
            if self.nodes[i].away {
                // It is taken from where it is made as early as it is needed.
                continue;
            }
            let key = self.nodes[i].links.key;
            let late = key.map_or(0, |k| output[k]);
            // Whoever listens for itself waits for the latest of its keys.
            let ears = self.nodes[i].links.ears.iter();
            let heard = ears.map(|e| output[e.1]).max();
            let late = late.max(heard.unwrap_or(0));
            if let Some(needs) = tracks.get(i) {
                if needs.fed {
                    // What it is fed with comes a block late in any case.
                    let hold = match heard.is_some() || needs.listens && key.is_some() {
                        true => BLOCK + late,
                        false => BLOCK.max(late.saturating_sub(needs.rack)),
                    };
                    holds[i] = Some((hold, hold));
                    output[i] = hold + needs.rack + needs.effect;
                } else if needs.hears(key.is_some(), heard.is_some()) {
                    // The key of this block is there for the next one.
                    let hold = BLOCK + late + needs.effect;
                    // Chains that listen are late by themselves.
                    let (inner, base) = (needs.late(hold), hold);
                    let own = needs.inner.is_none()
                        || needs.listens && key.is_some()
                        || needs.ears && heard.is_some();
                    let hold = if own { base.saturating_sub(inner) } else { 0 };
                    holds[i] = Some((hold, base));
                    output[i] = inner + hold + needs.rack;
                } else if needs.tied {
                    // Late by its own devices, and by its key if that is later.
                    let inner = needs.late(0);
                    let hold = late.saturating_sub(needs.rack + inner);
                    holds[i] = Some((hold, 0));
                    output[i] = inner + hold + needs.rack;
                } else {
                    output[i] = late;
                }
                continue;
            }
            let rack = self.nodes[i].rack.as_mut();
            let (listens, latency) = rack.map_or((false, 0), |r| (r.1.listens(), r.1.latency()));
            let listens = listens || heard.is_some();
            let before = if listens { 0 } else { latency };
            input[i] = input[i].max(late.saturating_sub(before));
            output[i] = input[i] + latency;
        }
        self.into.copy_from_slice(&input);
        let direct = (0..self.nodes.len()).filter(|&i| self.direct(i) || self.port(i).is_some());
        let lead = direct.map(|i| output[i]).max().unwrap_or(0);
        // What is on its way to another graph has to get there in the end.
        let away = (0..self.nodes.len()).filter(|&i| self.nodes[i].away);
        let lead = away.map(|i| input[i]).fold(lead, usize::max);
        // The part that is played live is heard as late as this, so it is as
        // little as it can be. Else it is whole blocks.
        let whole = if self.exact { lead } else { lead.next_multiple_of(BLOCK) };
        self.lead = (whole + self.spare).max(ahead);
        if self.lead == 0 && output.iter().all(|v| *v == 0) {
            return holds;
        }
        for i in 0..self.nodes.len() {
            let own = output[i];
            let to = match self.nodes[i].links.out {
                Out::Node(to) if !self.nodes[i].away => input[to] - own,
                _ => 0,
            };
            let sends = self.nodes[i].links.sends.iter();
            let sends = sends.map(|s| Wait::new(input[s.0] - own)).collect();
            let late = self.nodes[i].links.key.map_or(own, |k| output[k]);
            // Nothing waits where nothing is worked out.
            let late = if self.nodes[i].away { own } else { late };
            // A track's keys arrive for its next block, and are held for the
            // latest of them. A bus has them in step with its input.
            let ears = self.nodes[i].links.ears.iter().map(|e| output[e.1]);
            let own_key = self.nodes[i].links.key.map(|k| output[k]);
            let latest = ears.clone().chain(own_key).max().unwrap_or(0);
            let all = if i < tracks.len() { latest } else { input[i] };
            let ears = ears
                .map(|late| Wait::new(all.saturating_sub(late)))
                .collect();
            let held = i < tracks.len() && holds[i].is_none();
            let early = if held { own } else { 0 };
            let n = &mut self.nodes[i];
            n.waits = Waits {
                early: [Wait::new(early), Wait::new(early)],
                raw: Wait::default(),
                spouts: n.spouts.iter().map(|_| Wait::new(early)).collect(),
                out: Wait::new(to),
                sends,
                key: Wait::new(own - late),
                hear: Wait::new(all.saturating_sub(late)),
                given: Default::default(),
                ears,
                stem: Wait::new(self.lead.saturating_sub(own)),
                printed: vec![0.; BLOCK * 2],
                // A track is tapped ahead of the wait for its key.
                cue: Wait::new(self.lead.saturating_sub(if held { 0 } else { own })),
                own,
            };
            if let Some((_, rack)) = &mut n.rack {
                n.waits.raw = Wait::new(rack.latency());
                if let Some(late) = rack.strip_key().filter(|_| n.given.is_some()) {
                    n.waits.given = [Wait::new(late), Wait::new(late)];
                }
                rack.behind(input[i]);
            }
            if let Some(strip) = &mut n.strip {
                strip.visit(&mut |l| l.behind(own));
                if held {
                    // The fader comes ahead of the wait.
                    strip.fader(&mut |l| l.behind(0));
                }
            }
        }
        holds
    }
    /// Nothing that node `j` feeds is earlier than what comes out of it.
    fn pass_on(&self, j: usize, late: usize, input: &mut [usize]) {
        let l = &self.nodes[j].links;
        let out = match l.out {
            Out::Node(to) => Some(to),
            _ => None,
        };
        for to in out.into_iter().chain(l.sends.iter().map(|s| s.0)) {
            input[to] = input[to].max(late);
        }
    }
    /// As `feed`, with every way as long as it has to be. A way that is closed
    /// carries silence, so nothing old waits in it.
    pub(super) fn feed_late(&mut self, i: usize, spans: Spans<'_>, frames: usize) {
        let mut buf = [0f32; BLOCK * 2];
        let buf = &mut buf[..frames * 2];
        for s in 0..=self.nodes[i].links.sends.len() {
            let Some((to, level)) = self.nodes[i].late(s, spans, buf) else {
                continue;
            };
            for (y, x) in self.nodes[to].pre.iter_mut().zip(&*buf) {
                *y += x * level;
            }
        }
    }
}
impl Node {
    /// What arrives at the output, or at send `s - 1`, after its wait. Returns
    /// where that is and the level it still has to take.
    pub(super) fn late(
        &mut self,
        s: usize,
        spans: Spans<'_>,
        buf: &mut [f32],
    ) -> Option<(usize, f32)> {
        let n = self;
        let (to, level, early, open) = match s.checked_sub(1) {
            None => match n.links.out {
                Out::Node(to) => (to, 1., false, n.goes()),
                _ => return None,
            },
            Some(s) => {
                let (to, level, early) = n.links.sends[s];
                (to, level, early, n.sends(s))
            }
        };
        if open {
            let tap = match (s, early) {
                (0, _) => n.given(),
                (s, early) => n.tap(s - 1, early),
            };
            buf.copy_from_slice(&tap[..buf.len()]);
        } else {
            buf.fill(0.);
        }
        // All that moves is taken ahead of the wait.
        let line = s.checked_sub(1).and_then(|s| {
            let line = n.strip.as_mut()?.sends[s].as_mut()?;
            (!line.still()).then_some(line)
        });
        match line {
            Some(line) => {
                let [gate, _] = &mut n.sent[s - 1];
                for (f, at) in buf.chunks_exact_mut(2).zip(super::frames(spans)) {
                    let level = super::read(line, at) * MAX_GAIN * gate.next()[0] as f32;
                    f[0] *= level;
                    f[1] *= level;
                }
            }
            None if s > 0 && open => {
                for f in buf.chunks_exact_mut(2) {
                    let level = match super::moving(&n.sent[s - 1]) {
                        true => super::along(&mut n.sent[s - 1]),
                        false => level,
                    };
                    f[0] *= level;
                    f[1] *= level;
                }
            }
            None => {}
        };
        match s.checked_sub(1) {
            None => n.waits.out.run(buf),
            Some(s) => n.waits.sends[s].run(buf),
        }
        Some((to, 1.))
    }
}

/// The frames that are on their way through the waits.
#[derive(Default)]
pub(in crate::audio) struct Ahead {
    /// How many there are of them.
    lead: usize,
    /// How many of them are still to be run ahead.
    missing: usize,
    /// Frames already run past the end of the song.
    pub past: i64,
}
impl Ahead {
    /// At the end of the song, a clock that goes on for one more block, and how
    /// many of its frames still belong to the song. The cursor stops there.
    /// `most` is the length of a step.
    pub fn run_on(&mut self, cursor: &mut Transport, most: usize) -> Option<(Transport, usize)> {
        if self.lead == 0 {
            return None;
        }
        let from = cursor.position();
        let mut probe = cursor.clone();
        let mut left = most;
        while let Some(span) = probe.next_span(left) {
            left -= (span.end - span.start) as usize;
        }
        if left == 0 {
            return None;
        }
        let at = from + self.past;
        self.past += left as i64;
        *cursor = probe;
        let mut clock = Transport::new(0..at + most as i64).ok()?;
        clock.seek(at).ok()?;
        Some((clock, most - left))
    }
}
impl Ahead {
    /// The song goes on after all, before its end was heard: what was run past
    /// it belongs to the song. Returns how much that is.
    pub fn go_on(&mut self) -> i64 {
        std::mem::take(&mut self.past)
    }
    /// They have been run by somebody else.
    pub fn filled(&mut self) {
        self.missing = 0;
    }
    /// Not all that the mix is behind has been run.
    pub fn empty(&self) -> bool {
        self.missing > 0
    }
    /// A step ends where the first frame that is heard begins.
    pub fn room(&self, most: usize) -> usize {
        match self.missing {
            0 => most,
            n => most.min(n),
        }
    }
    /// How much of a step that was just finished belongs to the song, as late
    /// as the mix is. None if all of it was run ahead. It had `frames`, and the
    /// cursor has gone on by `now` of them.
    fn due(&mut self, frames: usize, now: usize) -> Option<usize> {
        if self.lead == 0 {
            return Some(now);
        }
        if self.missing > 0 {
            self.missing = self.missing.saturating_sub(frames);
            return None;
        }
        // The end was `past` frames ago, and is heard `lead` frames after that.
        let left = (frames + self.lead) as i64 - self.past;
        Some(left.clamp(0, frames as i64) as usize)
    }
}
impl Graph {
    /// How many frames more than `old` this one runs ahead of what is heard.
    fn more(&self, old: &Self) -> usize {
        self.ahead.lead.saturating_sub(old.ahead.lead - old.ahead.missing)
    }
    /// Before another graph takes over, end softly wherever it goes on at
    /// another moment than this one. True if it does anywhere.
    pub(in crate::audio) fn finish(&mut self, new: &mut Self) -> bool {
        let mut any = false;
        for (old, new) in self.sources.iter_mut().zip(&mut new.sources) {
            any |= !old.away && !new.away && old.part(new);
        }
        let more = new.more(self);
        any | match (&mut self.router, &mut new.router) {
            (Some(old), Some(new)) => old.finish(new, more),
            _ => false,
        }
    }
    /// What is under way on the buses goes on in this graph.
    pub(in crate::audio) fn adopt_router(&mut self, old: &mut Self) {
        let more = self.more(old);
        self.lift.follow(&old.lift);
        if let (Some(new), Some(old)) = (&mut self.router, &mut old.router) {
            new.take_over(old, more);
        }
    }
    /// The gains of a track go on, whoever had them and has them now: its fader
    /// is in the mixer until somebody wants the sound ahead of it.
    pub(in crate::audio) fn follow_strip(&mut self, i: usize, old: &Self) {
        self.mixer.follow_track(i, &old.mixer);
        let faded = |g: &Self| {
            let n = g.router.as_ref().and_then(|r| r.nodes[..r.tracks].get(i));
            n.filter(|n| n.fader).map(|n| n.gain)
        };
        match (faded(self), faded(old)) {
            (Some(_), None) => {
                if let (Some(r), Some([a, b, c, d, _])) = (&mut self.router, old.mixer.gains(i)) {
                    r.nodes[i].gain = Some([a, b, c, d].map(|x| x as f32));
                }
                self.mixer.stand(i, None);
            }
            (None, Some(Some(m))) => {
                let [a, b, c, d] = m.map(f64::from);
                self.mixer.stand(i, Some([a, b, c, d, a.max(d)]));
            }
            _ => {}
        }
        // What a solo kept away was silent behind the mixer.
        let shut = old.router.as_ref().and_then(|r| r.nodes.get(i));
        if self.router.is_none() && shut.is_some_and(|n| !n.goes()) {
            self.mixer.stand(i, Some([0.; 5]));
        }
    }
    /// The same for all tracks.
    pub(in crate::audio) fn follow_strips(&mut self, old: &Self) {
        (0..self.mixer.len()).for_each(|i| self.follow_strip(i, old));
    }
    /// The inserts that the mixer has go on with what they hold.
    pub(in crate::audio) fn follow_inserts(&mut self, old: &mut Self) {
        for i in 0..self.sources.len().min(old.sources.len()) {
            self.mixer.follow_sound(i, &mut old.mixer);
        }
    }
    /// Frames of the mix that are under way behind the cursor.
    pub(in crate::audio) fn lead(&self) -> usize {
        self.ahead.lead
    }
    /// The next block of the finished mix and how many frames it holds.
    pub(in crate::audio) fn block(&mut self, out: &mut [Frame; BLOCK]) -> Result<usize> {
        loop {
            if let Some(due) = self.stride(out)? {
                return Ok(due);
            }
        }
    }
    /// One step of the engine, with what hardware gives back for it. Whoever
    /// wants all that is made, and not only the finished mix, asks here.
    pub(in crate::audio) fn turn(&mut self, out: &mut [Frame; BLOCK]) -> Result<usize> {
        self.crane.iter_mut().for_each(|c| c.before());
        let before = self.now;
        let frames = self.step(out)?;
        self.unveil();
        self.stepped = (self.now - before) as usize;
        let stepped = self.stepped;
        self.unsent += stepped;
        self.crane.iter_mut().for_each(|c| c.after(stepped));
        self.load_up(stepped);
        Ok(frames)
    }
    /// What this step has sent to hardware goes along with what it gives to the
    /// live part, which takes it to the device.
    fn load_up(&mut self, frames: usize) {
        let Some((crane, joint)) = self.crane.as_ref().zip(self.joint.as_mut()) else {
            return;
        };
        if let (Some(p), true) = (&mut joint.parcel, frames > 0) {
            p.load(crane, frames);
            self.unsent = 0;
        }
    }
    /// The same for the mix. None while the mix is still behind the start.
    pub(in crate::audio) fn stride(&mut self, out: &mut [Frame; BLOCK]) -> Result<Option<usize>> {
        let frames = self.turn(out)?;
        Ok(self.due(frames))
    }
    /// How much of the step that was just finished belongs to the song, as late
    /// as the mix is. `frames` are those that the cursor has gone on by.
    pub(in crate::audio) fn due(&mut self, frames: usize) -> Option<usize> {
        self.ahead.due(self.stepped, frames)
    }
    /// Go on from another graph at the same cursor. What it had run ahead need
    /// not be run again.
    pub(in crate::audio) fn inherit(&mut self, old: &Graph) {
        self.ahead.missing = self.more(old);
        self.ahead.past = old.ahead.past;
        let at = self.cursor.position();
        if self.ahead.past > 0 && (at as u64) < self.limit {
            // Something was launched just before the end was heard.
            let past = self.ahead.go_on();
            let _ = self.cursor.seek((at + past).min(self.limit as i64));
        }
    }
}
