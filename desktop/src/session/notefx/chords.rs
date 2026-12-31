// SPDX-License-Identifier: GPL-3.0-or-later
//! Moves notes into the chord that is held on another track or on a MIDI
//! channel of the same one, or into the key of the project.
//!
//! In a song the chords of the other track are read from its notes, with their
//! effects, wherever the timeline is. No audio and no other thread is involved,
//! so playback, export and stems agree. Live keys are told the chord of the
//! moment by the interface.
use super::{more::*, *};
use crate::audio::automation::{Curve, Foreseen};
use std::{collections::VecDeque, sync::Mutex};

pub(super) const TRACK: usize = 1;
pub(super) const SPECS: &[Spec] = &[
    choice("Chord from", &["Track", "MIDI channel", "Project key"]),
    spec("Track", (0, i16::MAX), 0, 1, Show::Named("None")),
    spec("Channel", (1, 16), 16, 1, Show::Number),
    choice("Move", &["Nearest", "Up", "Down"]),
    choice(
        "No chord",
        &["Last chord", "Play as is", "Silent", "Project key"],
    ),
    choice("Key gives", &["All notes", "Triad", "Seventh"]),
];
/// The key of the project says the chord, always or where there is none.
pub(super) const KEY: i16 = 2;
pub(super) const STAY: i16 = 3;
/// The identity of the track a device listens to, if it does.
pub fn source(d: &Device) -> Option<u16> {
    let at = place(d)?;
    (d.get(at) > 0).then(|| d.get(at) as u16)
}
/// The setting that says which track a device listens to.
pub fn place(d: &Device) -> Option<usize> {
    match d.kind {
        Kind::ChordFit if d.get(0) == 0 => Some(TRACK),
        Kind::Receiver => Some(receive::TRACK),
        _ => None,
    }
}

impl Chain {
    /// Whether a device in here listens to this track.
    pub fn hears(&self, id: u16) -> bool {
        self.all().iter().any(|d| source(d) == Some(id))
    }
    /// Let its devices hear other tracks, by their routing identities. Zero is
    /// none.
    pub fn relisten(&mut self, to: impl Fn(u16) -> u16) {
        self.each_mut(&mut |d| {
            let at = place(d).unwrap_or(0);
            if let (Some(id), Some(v)) = (source(d), d.values.get_mut(at)) {
                *v = i16::try_from(to(id)).unwrap_or(0);
            }
        });
    }
}

pub(super) struct ChordFit {
    /// The MIDI channel that says the chord.
    channel: Option<u8>,
    way: i16,
    without: i16,
    /// Takes the chord from the key, and so many notes of it. Zero for all.
    key: bool,
    notes: usize,
    held: Vec<(u64, u8)>,
    list: Vec<(Time, u16)>,
    last: u16,
}
impl ChordFit {
    pub fn new(m: &Make) -> Self {
        Self {
            channel: (m.d.get(0) == 1).then(|| m.d.get(2) as u8 - 1),
            key: m.d.get(0) == KEY,
            notes: [0, 3, 4][m.d.get(5) as usize],
            way: m.d.get(3),
            without: m.d.get(4),
            held: Vec::with_capacity(HELD),
            list: vec![],
            last: 0,
        }
    }
    fn chord(&mut self, at: Time, now: &Now) -> u16 {
        let held = match (self.channel, now.board) {
            (Some(_), _) => self.held.iter().fold(0, |c, h| c | 1 << (h.1 % 12)),
            (None, Some(board)) => board.chord(),
            (None, None) => {
                let i = self.list.partition_point(|c| c.0 <= at);
                let (now, before) = self.list[..i]
                    .split_last()
                    .map_or((0, &[][..]), |x| (x.0 .1, x.1));
                // What was held last, also when no note asked for it then.
                let known = before.iter().rev().map(|c| c.1).find(|c| *c != 0);
                self.last = known.unwrap_or(self.last);
                now
            }
        };
        if held != 0 {
            self.last = held;
        }
        match self.without {
            0 if held == 0 => self.last,
            _ => held,
        }
    }
}
/// The key of a chord that a key goes to.
fn fit(key: i32, chord: u16, way: i16) -> Option<i32> {
    let there = |k: &i32| (0..128).contains(k) && chord >> k.rem_euclid(12) & 1 != 0;
    match way {
        1 => (key..key + 12).find(there),
        2 => (key - 11..=key).rev().find(there),
        _ => (0..12).flat_map(|d| [key - d, key + d]).find(there),
    }
}
impl Extra for ChordFit {
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        match e.act {
            Act::Close => out.push(e),
            Act::On => {
                if self.channel == Some(e.channel & 15) {
                    if self.held.len() < HELD {
                        self.held.push((e.id, e.key));
                        self.last = self.held.iter().fold(0, |c, h| c | 1 << (h.1 % 12));
                    }
                    return;
                }
                let of = |key: key::Key| match self.notes {
                    0 => key.classes(),
                    n => key.chord(n),
                };
                let chord = match self.key {
                    true => now.key(e.at).map_or(0, of),
                    false => match self.chord(e.at + now.grid, now) {
                        0 if self.without == STAY => now.key(e.at).map_or(0, |k| k.classes()),
                        chord => chord,
                    },
                };
                // Every note belongs to a project without a key.
                if chord == 0 && self.key {
                    out.push(e);
                } else if chord == 0 {
                    if self.without != 2 {
                        out.push(e);
                    }
                } else if let Some(key) = fit(e.key as i32, chord, self.way) {
                    out.push(Event {
                        key: key as u8,
                        ..e
                    });
                }
            }
            Act::Off => match self.held.iter().position(|h| h.0 == e.id) {
                Some(i) => {
                    self.held.swap_remove(i);
                }
                None => out.push(e),
            },
            Act::Control | Act::Shape => {}
        }
    }
    fn due(&self) -> Option<Time> {
        None
    }
    fn play(&mut self, _: Time, _: &Now, _: &mut Vec<Event>) {}
    fn idle(&self) -> bool {
        self.held.is_empty()
    }
    fn reset(&mut self) {
        self.held.clear();
        self.last = 0;
    }
    fn turn(&mut self, m: &Make) {
        // Where the chord comes from is settled.
        self.channel = self.channel.map(|_| m.d.get(2) as u8 - 1);
        self.notes = [0, 3, 4][m.d.get(5) as usize];
        (self.way, self.without) = (m.d.get(3), m.d.get(4));
    }
    fn chords(&mut self, list: &[(Time, u16)]) {
        self.list = list.to_vec();
    }
}

/// Pitch classes that are held on a track, from each frame of the timeline on.
pub type Chords = Arc<[(u64, u16)]>;
/// Chords of the last tracks with patches among their effects.
type Heard = (Plan, Vec<Clip>, Vec<Curve>, Chords);
static HEARD: Mutex<VecDeque<Heard>> = Mutex::new(VecDeque::new());
impl Plan {
    /// What the devices of a track that listen to other tracks need to know.
    pub(super) fn listen(
        s: &Session,
        t: &Track,
        fx: &Chain,
        sections: &Arc<[Section]>,
    ) -> Vec<(u16, Chords)> {
        let mut out: Vec<(u16, Chords)> = vec![];
        let asks = |d: &&Device| d.plays() && d.kind == Kind::ChordFit;
        for id in fx.all().into_iter().filter(asks).filter_map(source) {
            let known = out.iter().any(|x| x.0 == id);
            let other = s.tracks.iter().find(|o| o.lane.routing.id == id);
            // A track that is gone, or listens to itself, says nothing.
            let Some(other) = other.filter(|o| !known && !std::ptr::eq(*o, t)) else {
                continue;
            };
            out.push((id, Self::held(s, other, sections)));
        }
        out
    }
    /// Every change of the notes a track holds along the timeline. A track that
    /// is muted still says its chords, so a guide need not be heard.
    pub fn held(s: &Session, t: &Track, sections: &Arc<[Section]>) -> Chords {
        let (rate, ahead) = (s.rate, s.rate.u64() * 600);
        let Ok(mut seq) = t.sequence() else {
            return Arc::new([]);
        };
        // What it hears itself is left out, so no two tracks wait in a ring.
        seq.fx.each_mut(&mut |d| d.on &= source(d).is_none());
        let plan = Self::within(s, t, &seq, sections.clone());
        // Patches work for every frame of the song, which is only worth it
        // once for the same notes.
        let costly = plan.fx.all().iter().any(|d| d.plays() && d.patch.is_some());
        let clips = &*t.laid();
        let foreseen = Foreseen::new(s, t);
        let look = |k: usize, frame: u64| {
            let at = frame.saturating_sub(ahead);
            foreseen.as_ref().map_or(0., |f| f.at(k, at))
        };
        let look = foreseen.as_ref().map(|_| &look as Look);
        let curves = match look {
            Some(_) => t.lane.curves.clone(),
            None => vec![],
        };
        let known = || HEARD.lock().unwrap_or_else(|e| e.into_inner());
        if costly {
            let all = known();
            let same = |h: &&Heard| h.1 == clips && h.2 == curves && h.0.same(&plan);
            if let Some(h) = all.iter().find(same) {
                return h.3.clone();
            }
        }
        let mut moves: Vec<(u64, i8, u8)> = vec![];
        for part in Self::parts(clips, rate).iter().filter(|p| !p.silent) {
            let span = part.span(ahead);
            let (begin, end) = (part.begin + ahead, part.end + ahead);
            let last = if part.rings() { u64::MAX } else { end };
            let mut pass = plan.pass_over(span, part.flow(), part.rings());
            let mut held: Vec<(u64, u64, u8)> = vec![];
            let mut take = |cue: Cue| {
                if cue.on {
                    held.push((cue.id, cue.frame.max(begin), cue.key));
                } else if let Some(i) = held.iter().position(|h| h.0 == cue.id) {
                    let (_, from, key) = held.swap_remove(i);
                    let to = cue.frame.min(last);
                    if to > from {
                        moves.extend([(from, 1, key % 12), (to, -1, key % 12)]);
                    }
                }
            };
            pass.led(end, look, &mut take, |_| {});
            if end < span.end() {
                pass.close_led(end, look);
            }
            pass.led(
                end + plan.tail() + plan.longest_note(),
                look,
                &mut take,
                |_| {},
            );
        }
        moves.sort_unstable();
        let mut count = [0i32; 12];
        let mut out: Vec<(u64, u16)> = vec![];
        for (i, &(at, by, class)) in moves.iter().enumerate() {
            count[class as usize] += by as i32;
            if moves.get(i + 1).is_some_and(|n| n.0 == at) {
                continue;
            }
            let chord = (0..12).filter(|c| count[*c] > 0).map(|c| 1 << c).sum();
            if out.last().map_or(0, |o| o.1) != chord {
                out.push((at.saturating_sub(ahead), chord));
            }
        }
        let out: Chords = out.into();
        if costly {
            let mut all = known();
            if all.len() == 8 {
                all.pop_front();
            }
            all.push_back((plan, clips.to_vec(), curves, out.clone()));
        }
        out
    }
    /// Chords of the timeline on the clock of one pass, which may lie in a loop
    /// or play at another place than it was written for.
    pub(super) fn chords(&self, list: &Chords, span: &Span, timing: &Timing) -> Vec<(Time, u16)> {
        // Echoes may ask for a while after the end.
        let after = self.rate().u64() as i64 * 20;
        let mut out: Vec<(Time, u16)> = vec![];
        let end = (span.to - span.from) as i64 + after;
        let song = span.song;
        let mut p = 0i64;
        while p < end && out.len() < 200_000 {
            let frame = song.frame(p);
            let i = list.partition_point(|c| c.0 <= frame);
            let chord = i.checked_sub(1).map_or(0, |i| list[i].1);
            if out.last().is_none_or(|o| o.1 != chord) {
                out.push((timing.time(span.from + p as u64), chord));
            }
            // Within a loop, and before the timeline begins, the place in the
            // song is not where the pass has got to.
            let place = song.at + p;
            let (from, to) = (song.from as i64, (song.from + song.lap) as i64);
            let looped = song.lap > 0 && (from == 0 || place >= from);
            let here = if looped { frame as i64 } else { place };
            let mut next = list.get(i).map_or(i64::MAX, |c| c.0 as i64 - here);
            if looped {
                next = next.min(to - here);
            } else if song.lap > 0 {
                next = next.min(from - here);
            }
            if next == i64::MAX {
                break;
            }
            p += next.max(1);
        }
        out
    }
}
