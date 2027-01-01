// SPDX-License-Identifier: GPL-3.0-or-later
//! What hosted plug-ins need of the mix around them: notes on their way through
//! note effects, controllers, further outputs that sound on tracks of their own,
//! and tails.
//!
//! A track that carries an output of another one gets it a block later, by the
//! same way that side-chains take, and everything else waits for it. So the
//! tracks of a block can still be worked out in any order.
use super::{
    before::Asides,
    automation::{Line, Param, Visit},
    notes::Notes,
    plugins::{live, long::Long, Host, Midi, Wanted},
    sound::{overheard::Over, Wait},
    *,
};
use session::{hosted::Spot, Lane, Section};
use std::sync::atomic::Ordering::Acquire;

pub(super) const NOBODY: &str =
    "Note effects need a plug-in instrument or a patch on their track to play their notes";
/// Frames between two looks at a controller that moves.
const LOOK: u64 = 16;
/// Messages kept for one track.
const MOST: usize = 4096;

/// A note effect in front of an instrument.
pub(super) struct Player {
    host: Host,
    /// Its place among those of the chain.
    pub at: usize,
    pub sides: Asides,
    /// Whoever looks at one of them.
    pub over: Option<Over>,
    silence: [f32; BLOCK * 2],
    /// Controllers that it sent in this block.
    midi: Vec<Midi>,
    /// Keys that it holds.
    down: u128,
}
impl Player {
    pub fn all(s: &Session, lane: &Lane, lines: &mut Vec<Line>) -> Result<Vec<Self>> {
        let players = lane.players.iter().enumerate().filter(|(_, p)| p.on);
        players
            .map(|(i, p)| {
                let mut host = Host::for_mix(&p.plugin, 0, s.rate)?;
                let mine = |p: &Param| matches!(p, Param::Player { at, .. } if *at as usize == i);
                host.bind(automation::take(lines, mine), &p.plugin);
                Ok(Self {
                    at: i,
                    over: None,
                    sides: Asides::new(s, &p.plugin, &host),
                    host,
                    silence: [0.; BLOCK * 2],
                    midi: Vec::with_capacity(MOST),
                    down: 0,
                })
            })
            .collect()
    }
    pub fn visit(&mut self, f: Visit) {
        self.host.visit(f);
    }
    /// Put what it makes of the notes of a block in their place.
    pub fn run(&mut self, notes: &mut Notes, frames: usize) -> Result<()> {
        let pcm = &mut self.silence[..frames * 2];
        pcm.fill(0.);
        let feed = plugins::Feed {
            sides: self.sides.take(frames),
            ..Default::default()
        };
        self.host
            .process_fed(pcm, &notes.events, &notes.touches, feed)?;
        self.midi.clear();
        if self.host.lost() {
            // The notes go on without it.
            return Ok(());
        }
        notes.events.clear();
        let before = self.down;
        for m in self.host.heard() {
            let [status, key, velocity] = m.data;
            match status >> 4 {
                9 if velocity > 0 => {
                    self.down |= 1 << key;
                    notes.events.push((m.at, key, velocity));
                }
                8 | 9 => {
                    self.down &= !(1 << key);
                    notes.events.push((m.at, key, 0));
                }
                _ => self.midi.push(*m),
            }
        }
        // Curves only mean something for a key that still sounds.
        let events = &notes.events;
        let sounds = |at: u16, key: u8| {
            let last = events.iter().rev().find(|e| e.0 <= at && e.1 == key);
            last.map_or(before >> key & 1 != 0, |e| e.2 > 0)
        };
        notes.touches.retain(|t| sounds(t.at, t.key));
        notes.tells.retain(|t| events.iter().any(|e| e.1 == t.0));
        notes
            .carried
            .retain(|c| events.contains(&(c.0, c.1, 1)) || sounds(c.0, c.1));
        Ok(())
    }
}

/// Further outputs of an instrument over one block.
pub(super) struct Outs {
    waits: Vec<Wait>,
    /// What came since the source was last asked for a stretch.
    fresh: Vec<Vec<f32>>,
    block: Vec<Vec<f32>>,
}
impl Outs {
    pub fn new(host: &Host, count: usize) -> Option<Self> {
        let count = count.min(host.outs());
        let room = || (0..count).map(|_| Vec::with_capacity(BLOCK * 4)).collect();
        (count > 0).then(|| Self {
            waits: (0..count).map(|_| Wait::default()).collect(),
            fresh: room(),
            block: room(),
        })
    }
    /// Delay all of them by as much as the track's devices are ahead.
    pub fn hold(&mut self, frames: usize) {
        self.waits.iter_mut().for_each(|w| *w = Wait::new(frames));
    }
    pub fn take(&mut self, host: &Host, frames: usize) {
        let all = host.further().chunks_exact(frames * 2);
        let outs = self.fresh.iter_mut().zip(&mut self.waits);
        for ((fresh, wait), pcm) in outs.zip(all) {
            // Only the end of a run-up is heard.
            if fresh.len() + pcm.len() > fresh.capacity() {
                fresh.clear();
            }
            let at = fresh.len();
            fresh.extend_from_slice(pcm);
            wait.run(&mut fresh[at..]);
        }
    }
    pub fn begin(&mut self) {
        self.fresh.iter_mut().for_each(Vec::clear);
    }
    /// The last frames are the ones that were asked for.
    pub fn finish(&mut self, samples: usize) {
        for (block, fresh) in self.block.iter_mut().zip(&self.fresh) {
            let from = fresh.len().saturating_sub(samples);
            block.extend_from_slice(&fresh[from..]);
        }
    }
}
/// The end of such an output on another track.
pub(super) struct Feed {
    from: usize,
    out: usize,
    block: Vec<f32>,
    at: usize,
    /// Holds the track's own audio back until the other comes.
    own: Wait,
}
impl Feed {
    pub fn new((from, out): (usize, u8)) -> Self {
        Self {
            from,
            out: out.into(),
            block: Vec::with_capacity(BLOCK * 2),
            at: 0,
            own: Wait::new(BLOCK),
        }
    }
    pub fn run(&mut self, dst: &mut [f32]) {
        self.own.run(dst);
        let rest = self.block.get(self.at..).unwrap_or(&[]);
        for (y, x) in dst.iter_mut().zip(rest) {
            *y += x;
        }
        self.at += dst.len();
    }
}
/// Hand the further outputs of the last block to the tracks that carry them.
pub(super) fn pass_outs(sources: &mut [Source]) {
    if !sources.iter().any(|s| s.feed.is_some()) {
        return;
    }
    for i in 0..sources.len() {
        let Some(mut feed) = sources[i].feed.take() else {
            continue;
        };
        feed.at = 0;
        feed.block.clear();
        let from = sources.get(feed.from).and_then(|s| s.outs.as_ref());
        if let Some(block) = from.and_then(|o| o.block.get(feed.out)) {
            feed.block.extend_from_slice(block);
        }
        sources[i].feed = Some(feed);
    }
    for outs in sources.iter_mut().filter_map(|s| s.outs.as_mut()) {
        outs.block.iter_mut().for_each(Vec::clear);
    }
}

/// A controller that an instrument is sent, with its curve.
struct Knob {
    cc: u8,
    line: Line,
    last: Option<u16>,
}
/// A message from a plug-in, or from what plays before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sent {
    /// Performance frame, as launches have it.
    pub frame: u64,
    pub track: usize,
    pub data: [u8; 3],
}
/// Controllers on their way to an instrument, and what is heard from it.
pub(super) struct Heard {
    track: usize,
    knobs: Vec<Knob>,
    /// Played by hand since the last block.
    live: Vec<(u16, [u8; 3])>,
    midi: Vec<Midi>,
    /// Exclusive messages of the note effects.
    long: Long,
    sent: Vec<Sent>,
}
impl Heard {
    pub fn new(track: usize, lane: &Lane, lines: &mut Vec<Line>, rate: Rate) -> Self {
        let own = lane.instrument().filter(|_| lane.midi.output.is_none());
        let controls = own.map_or(&[][..], |p| &p.controls);
        let knobs = controls.iter().map(|&(cc, value)| {
            let param = Param::Control(cc);
            let at = lines.iter().position(|l| l.param == param);
            let rest = value as f32 / 127.;
            Knob {
                cc,
                line: at.map_or_else(|| Line::fixed(param, rest, rate), |i| lines.swap_remove(i)),
                last: None,
            }
        });
        Self {
            track,
            knobs: knobs.collect(),
            live: Vec::with_capacity(256),
            midi: Vec::with_capacity(MOST),
            long: match lane.players.is_empty() {
                true => Long::none(),
                false => Long::default(),
            },
            sent: Vec::with_capacity(MOST),
        }
    }
    pub fn visit(&mut self, f: Visit) {
        self.knobs.iter_mut().for_each(|k| f(&mut k.line));
    }
    /// Something played by hand, on a frame of the stretch that comes.
    pub fn hand(&mut self, at: u16, data: [u8; 3]) {
        if self.live.len() < self.live.capacity() {
            self.live.push((at, data));
        }
    }
    fn renew(&mut self) {
        self.knobs.iter_mut().for_each(|k| k.last = None);
    }
    /// Everything besides notes for the timeline frames from `start` on.
    pub fn take(&mut self, start: u64, end: u64, players: &[Player]) -> (&[Midi], Option<&Long>) {
        self.midi.clear();
        self.midi
            .extend(self.live.drain(..).map(|(at, data)| Midi { at, data }));
        for k in &mut self.knobs {
            for at in start..end {
                // On the very frame where the curve breaks, and often between.
                let corner = k.line.corner(at);
                if k.last.is_some() && !corner && !at.is_multiple_of(LOOK) {
                    continue;
                }
                let x = k.line.hard(at).clamp(0., 1.);
                let fine = (x * 16383.).round() as u16;
                let value = if k.cc == 129 {
                    fine
                } else {
                    (x * 127.).round() as u16
                };
                if k.last.replace(value) != Some(value) && self.midi.len() < MOST {
                    let low = value as u8 & 127;
                    let data = match k.cc {
                        128 => [0xd0, low, 0],
                        129 => [0xe0, low, (value >> 7) as u8],
                        130 => [0xc0, low, 0],
                        cc => [0xb0, cc, low],
                    };
                    let at = (at - start) as u16;
                    self.midi.push(Midi { at, data });
                }
            }
        }
        for p in players {
            self.midi.extend_from_slice(&p.midi);
        }
        self.midi.sort_unstable_by_key(|m| m.at);
        self.long.clear();
        for p in players {
            // What did not fit was counted where it came from.
            self.long.add(p.host.said(), None);
        }
        let long = Some(&self.long).filter(|l| !l.is_empty());
        (&self.midi, long)
    }
    /// Remember what a plug-in sent in the block from performance frame `base`.
    pub fn note(&mut self, host: &Host, base: u64) {
        for m in host.heard() {
            self.send(base + m.at as u64, m.data);
        }
    }
    fn send(&mut self, frame: u64, data: [u8; 3]) {
        if self.sent.len() < MOST {
            self.sent.push(Sent {
                frame,
                track: self.track,
                data,
            });
        }
    }
}

impl Source {
    /// Tell the note effects where the song is.
    pub(super) fn lead_in(&mut self, at: u64, section: Section, jump: bool, lapped: bool) {
        if jump {
            self.heard.renew();
        }
        for p in &mut self.players {
            if jump || lapped || at == section.frame || !section.steady() {
                let _ = p.host.timing(at, section, jump);
                if jump {
                    p.down = 0;
                }
            }
        }
    }
    /// What the notes have become behind all note effects, for a recording.
    pub(super) fn note_players(&mut self, base: u64) {
        let Some(notes) = self.notes.as_ref().filter(|_| !self.players.is_empty()) else {
            return;
        };
        for &(at, key, velocity) in &notes.events {
            let status = if velocity > 0 { 0x90 } else { 0x80 };
            self.heard.send(base + at as u64, [status, key, velocity]);
        }
        for m in self.players.iter().flat_map(|p| &p.midi) {
            self.heard.send(base + m.at as u64, m.data);
        }
    }
    /// Every plug-in of the track.
    fn hosts(&mut self) -> impl Iterator<Item = &mut Host> {
        let players = self.players.iter_mut().map(|p| &mut p.host);
        players.chain(&mut self.host).chain(self.rack.hosts())
    }
}
impl Graph {
    /// Tell every plug-in what repeats.
    pub(super) fn tell_transport(&mut self, s: &Session, cycle: bool) {
        let rate = self.rate.f64();
        let range = cycle.then(|| {
            let (from, to) = s.cycle_range();
            let moment = |frame: u64| {
                let x = session::tempo::at(&self.sections, frame).here(frame);
                let beats = (frame - x.frame) as f64 * x.bpm.f64() / (60. * rate);
                (x.beats + beats, frame as f64 / rate)
            };
            (moment(from), moment(to))
        });
        for s in &mut self.sources {
            s.all(&mut |s| s.hosts().for_each(|h| h.transport(true, range)));
        }
        for host in self.router.iter_mut().flat_map(|r| r.hosts()) {
            host.transport(true, range);
        }
    }
    /// Something played by hand, for the next block of a plug-in instrument.
    pub(super) fn midi(&mut self, track: usize, message: [u8; 3]) {
        let Some(s) = self.sources.get_mut(track) else {
            return;
        };
        s.all(&mut |s| {
            if s.instrument {
                s.heard.hand(0, message);
            }
        });
    }
}
impl Graph {
    /// What plug-ins have sent in the last block.
    pub(super) fn sent(&mut self, f: &mut dyn FnMut(Sent)) {
        for s in &mut self.sources {
            s.all(&mut |s| s.heard.sent.drain(..).for_each(&mut *f));
        }
    }
}
impl performance::Board {
    /// A message as the project counts it.
    pub(super) fn told_sent(&self, sent: Sent) -> Sent {
        Sent {
            frame: self.gauge().back(sent.frame),
            ..sent
        }
    }
    /// Keep what plug-ins have sent while it is recorded.
    pub(super) fn collect_heard(&self, graph: &mut Graph) {
        let wanted = self.recording.load(Acquire);
        let mut all = None;
        graph.sent(&mut |sent| {
            if !wanted {
                return;
            }
            let all = all.get_or_insert_with(|| self.heard.lock());
            if let Ok(all) = all {
                if all.len() < MOST * 256 {
                    all.push_back(self.told_sent(sent));
                }
            }
        });
    }
    /// Messages of plug-ins for the one who records them.
    pub fn sent(&self) -> Vec<Sent> {
        let all = self.heard.lock();
        all.map(|mut m| m.drain(..).collect()).unwrap_or_default()
    }
}
impl Playback {
    /// Play on the plug-in instrument of a track. It is heard as late as the
    /// mix is ahead of the speakers.
    pub fn midi(&self, track: usize, message: [u8; 3]) {
        let _ = self.changes.send(Update::Midi(track, message));
    }
    /// Note down what plug-ins send from now on, or no longer.
    pub fn note_down(&self, on: bool) {
        self.board
            .recording
            .store(on, std::sync::atomic::Ordering::Release);
    }
    /// What they have sent since the last time.
    pub fn sent(&self) -> Vec<Sent> {
        self.board.sent()
    }
}

/// How long the plug-ins of a song ring on behind its end, as far as they have
/// told and are allowed to.
/// Counts as the project does, or as the engine for its copy.
pub(super) fn longest(s: &Session, cycle: bool) -> u64 {
    if cycle {
        return 0;
    }
    let all = s.seats().into_iter().filter(|x| x.1);
    let most = all.map(|(_, _, p)| p.rings(s.chosen)).max().unwrap_or(0);
    // A plug-in counts as the engine does.
    let most = match s.rate == s.chosen {
        true => most,
        // Never less than it asks for.
        false if most > 0 => s.chosen.back(most) + 1,
        false => 0,
    };
    // Notes may ring on behind the last clip.
    let held = s.tracks.iter().map(|t| t.overhang()).max().unwrap_or(0);
    (most + held).min(s.rate.most().saturating_sub(s.end()))
}
/// Tell which plug-ins are on the same track, for those that share a process
/// with their neighbours.
pub(super) fn neighbours(s: &Session) {
    let mut last = None;
    let mut all: Vec<Vec<u64>> = vec![];
    for (seat, _, p) in s.seats() {
        if last.replace(seat.owner) != Some(seat.owner) {
            all.push(vec![]);
        }
        all.last_mut().into_iter().for_each(|t| t.push(p.uid()));
    }
    super::plugins::neighbours(all.into_iter());
}
/// Load every plug-in that is in use, all at once.
pub(super) fn load(s: &Session) -> Vec<Arc<live::Instance>> {
    neighbours(s);
    let seats = s.seats().into_iter().filter(|x| x.1);
    live::prepare(seats.map(|(seat, _, p)| {
        let track = match (seat.owner, seat.spot) {
            (automation::Owner::Track(i), Spot::Own) if seat.way.path().is_empty() => Some(i),
            _ => None,
        };
        let outs = track.map_or(0, |i| s.outs_of(i)).min(p.has().outs.len());
        let wanted = Wanted {
            sides: p.side_bits(),
            outs: outs as u8,
            offline: false,
            rate: s.chosen,
        };
        (p, wanted)
    }))
}
