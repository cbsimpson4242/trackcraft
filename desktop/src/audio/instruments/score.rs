// SPDX-License-Identifier: GPL-3.0-or-later
//! Renders notes that are all known beforehand.
use super::{
    voices::{Allocator, Order, Start, Voice},
    Event, Program,
};
use anyhow::Result;
use std::collections::HashMap;

#[path = "padline.rs"]
mod padline;
pub use padline::PadLine;

/// Frames rendered before they are handed on. All voices sound in parallel.
const WINDOW: u64 = 1 << 15;

/// Everything one voice does.
#[derive(Clone, Debug, PartialEq)]
struct Script {
    at: u64,
    end: u64,
    start: Start,
    orders: Vec<(u64, Order)>,
}
/// All voices of a sequence, in the order they begin.
pub struct Score {
    scripts: Vec<Script>,
    len: u64,
}
impl Score {
    /// `events` must be in order. Everything ends at `len`.
    pub fn new(p: &Program, events: &[Event], len: u64) -> Self {
        let mut scripts: Vec<Script> = vec![];
        let mut index = HashMap::new();
        let mut allocator = Allocator::new(p.rate);
        for e in events.iter().take_while(|e| e.at < len) {
            allocator.event(p, e, &mut |serial, order| {
                let end = |left: u64| e.at.saturating_add(left).min(len);
                if let Order::Start(start) = order {
                    index.insert(serial, scripts.len());
                    scripts.push(Script {
                        at: e.at,
                        end: end(start.left),
                        start,
                        orders: vec![],
                    });
                    return;
                }
                let Some(&i) = index.get(&serial) else { return };
                let s: &mut Script = &mut scripts[i];
                match order {
                    Order::Release(left) => s.end = s.end.min(end(left)),
                    Order::Fade(left) | Order::Stop(left) => s.end = s.end.min(end(left as u64)),
                    Order::Cut => s.end = s.end.min(end(0)),
                    Order::Move { .. } => s.end = len,
                    _ => {}
                }
                s.orders.push((e.at, order));
            });
        }
        Self { scripts, len }
    }
    /// Frames that all voices take together.
    pub fn work(&self) -> u64 {
        self.scripts.iter().map(|s| s.end - s.at).sum()
    }
    #[cfg(test)]
    pub fn voices(&self) -> usize {
        self.scripts.len()
    }
    /// The stretch in which two scores can differ, if there is one.
    pub fn change(&self, next: &Self) -> Option<(u64, u64)> {
        let (a, b) = (&self.scripts, &next.scripts);
        let place = |s: &Script| (s.at, s.start.key, s.start.layer);
        let (mut i, mut j) = (0, 0);
        let (mut from, mut to) = (u64::MAX, 0);
        while i < a.len() || j < b.len() {
            let s = match (a.get(i), b.get(j)) {
                (Some(x), Some(y)) if x == y => {
                    (i, j) = (i + 1, j + 1);
                    continue;
                }
                (Some(x), y) if y.is_none_or(|y| place(x) <= place(y)) => {
                    i += 1;
                    x
                }
                (_, Some(y)) => {
                    j += 1;
                    y
                }
                _ => break,
            };
            (from, to) = (from.min(s.at), to.max(s.end));
        }
        (from < to).then_some((from, to))
    }
    /// All stretches in which two scores can differ. Those that are not
    /// further apart than `near` count as one.
    pub fn changes(&self, next: &Self, near: u64) -> Vec<(u64, u64)> {
        let mut all: Vec<(u64, u64)> = vec![];
        let (a, b) = (&self.scripts, &next.scripts);
        let place = |s: &Script| (s.at, s.start.key, s.start.layer);
        let (mut i, mut j) = (0, 0);
        while i < a.len() || j < b.len() {
            let s = match (a.get(i), b.get(j)) {
                (Some(x), Some(y)) if x == y => {
                    (i, j) = (i + 1, j + 1);
                    continue;
                }
                (Some(x), y) if y.is_none_or(|y| place(x) <= place(y)) => {
                    i += 1;
                    x
                }
                (_, Some(y)) => {
                    j += 1;
                    y
                }
                _ => break,
            };
            match all.last_mut() {
                Some(last) if s.at <= last.1 + near => last.1 = last.1.max(s.end),
                _ if s.at < s.end => all.push((s.at, s.end)),
                _ => {}
            }
        }
        all
    }
    /// Render between two frames. What comes out does not depend on where a
    /// render starts.
    pub fn render(
        &self,
        p: &Program,
        (from, to): (u64, u64),
        mut write: impl FnMut(&[[f32; 2]]) -> Result<()>,
    ) -> Result<()> {
        // Leave playback its share of the processors.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
        let threads = threads.clamp(1, 8);
        let to = to.min(self.len);
        let mut players: Vec<Player> = vec![];
        let mut next = 0;
        let mut pos = from;
        let mut sum = vec![];
        while pos < to {
            let end = (pos + WINDOW).min(to);
            while let Some(s) = self.scripts.get(next).filter(|s| s.at < end) {
                next += 1;
                if s.end > pos {
                    players.push(Player::new(p, s));
                }
            }
            // Voices with a past are played from their start.
            let work: u64 = players.iter().map(|x| x.work(end)).sum();
            let count = if work < 1 << 14 { 1 } else { threads };
            let share = work / count as u64 + 1;
            std::thread::scope(|scope| {
                let mut rest = &mut players[..];
                while !rest.is_empty() {
                    let (mut n, mut have) = (0, 0);
                    while n < rest.len() && have < share {
                        have += rest[n].work(end);
                        n += 1;
                    }
                    let (some, more) = std::mem::take(&mut rest).split_at_mut(n);
                    rest = more;
                    let mut run = move || some.iter_mut().for_each(|x| x.run(p, pos, end));
                    if count == 1 || rest.is_empty() {
                        run();
                    } else {
                        scope.spawn(run);
                    }
                }
            });
            sum.clear();
            sum.resize((end - pos) as usize, [0f32; 2]);
            for x in &players {
                for (y, x) in sum[x.first..].iter_mut().zip(&x.out) {
                    y[0] += x[0];
                    y[1] += x[1];
                }
            }
            players.retain(|x| x.script.end > end);
            p.finish(&mut sum);
            // Notes that ring past the last bar must still end in silence.
            let fade = p.rate.long(480);
            for (i, y) in sum.iter_mut().enumerate() {
                let left = self.len - pos - i as u64 - 1;
                if left < fade {
                    *y = y.map(|x| x * left as f32 / fade as f32);
                }
            }
            write(&sum)?;
            pos = end;
        }
        Ok(())
    }
}

struct Player<'a> {
    script: &'a Script,
    voice: Voice,
    at: u64,
    orders: usize,
    /// Where `out` begins in the window.
    first: usize,
    out: Vec<[f32; 2]>,
}
impl<'a> Player<'a> {
    fn new(p: &Program, script: &'a Script) -> Self {
        Self {
            script,
            voice: Voice::new(p, &script.start),
            at: script.at,
            orders: 0,
            first: 0,
            out: vec![],
        }
    }
    fn work(&self, end: u64) -> u64 {
        end.min(self.script.end).saturating_sub(self.at)
    }
    /// Play from `pos` to `end`, after everything before `pos` in silence.
    fn run(&mut self, p: &Program, pos: u64, end: u64) {
        self.first = self.at.saturating_sub(pos) as usize;
        self.out.clear();
        let mut waste = vec![];
        for (from, to) in [(self.at, pos), (pos.max(self.at), end)] {
            self.at = self.at.max(from);
            let to = to.min(self.script.end);
            while self.at < to {
                while let Some((_, order)) = self.next(self.at) {
                    self.voice.order(p, order);
                    self.orders += 1;
                }
                let next = self.script.orders.get(self.orders).map_or(to, |o| o.0);
                let mut n = (next.min(to) - self.at) as usize;
                let out = if from < pos {
                    n = n.min(WINDOW as usize);
                    waste.clear();
                    &mut waste
                } else {
                    &mut self.out
                };
                let old = out.len();
                out.resize(old + n, [0.; 2]);
                self.voice.render(p, &mut out[old..], None);
                self.at += n as u64;
            }
        }
    }
    fn next(&self, at: u64) -> Option<&'a (u64, Order)> {
        self.script.orders.get(self.orders).filter(|o| o.0 <= at)
    }
}
