// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of one stretch of sound.
//!
//! Every part is the source behind a soft mask, so nothing is made up and the
//! work is the same for whatever passes through: `Chain` keeps the masks, and
//! `Chain::part` puts a sound through them. It goes in this order:
//!
//! 1. The long window parts what holds on from what does not. Of the first, the
//!    mask of the bass takes the bass.
//! 2. The short window takes the hits out of the second, and everything low,
//!    which is the body of a drum.
//! 3. The voice is taken from what is left of both, then its consonants from
//!    that and from the hits.
//! 4. The rest is what remains.
//!
//! From the second round on, the first two steps look at the source without the
//! voice of the round before, so its slides are not taken for hits.
use super::{
    bass, masks,
    spectrum::{add, rise, without, Grid, Look, Sizes, Sound},
    voice,
};

/// Drums, bass, voice, what is held of the rest, and the rest.
pub const PARTS: usize = 5;

pub struct Chain {
    long: Look,
    short: Look,
    sung: Look,
    rounds: Vec<Round>,
    breath: Grid,
    tones: Grid,
}
#[derive(Default)]
struct Round {
    held: Grid,
    bass: Grid,
    hits: Grid,
    voice: Grid,
}
/// What a round makes of a sound.
struct Made {
    drums: Sound,
    bass: Sound,
    voice: Sound,
}
/// Up to where what does not hold on is the body of a drum, in Hz.
const BODY: (f32, f32) = (170., 320.);

impl Chain {
    /// Look at a sound and work out its masks.
    pub fn new(x: &[[f32; 2]], s: &Sizes, step: &mut dyn FnMut() -> bool) -> Option<Self> {
        let mut c = Self {
            long: Look::new(s.long),
            short: Look::new(s.short),
            sung: Look::new(s.sung),
            rounds: vec![],
            breath: Grid::default(),
            tones: Grid::default(),
        };
        let mut voice: Sound = vec![];
        let mut made = None;
        let mut heard = vec![];
        for _ in 0..s.rounds {
            let clean = match voice.is_empty() {
                true => x.to_vec(),
                false => without(x, &voice),
            };
            let mut round = c.steady(&clean, s);
            if !step() {
                return None;
            }
            let (drums, bass) = c.low(&clean, &round);
            let left = without(&without(x, &drums), &bass);
            (round.voice, heard) = c.sing(&left, s);
            voice = c.sung.through(&left, &[&round.voice]).remove(0);
            c.rounds.push(round);
            made = Some(Made {
                drums,
                bass,
                voice: voice.clone(),
            });
            if !step() {
                return None;
            }
        }
        let made = made?;
        let rest = without(&without(&without(x, &made.drums), &made.bass), &made.voice);
        let mut noise = made.drums;
        add(&mut noise, &rest);
        let centre = voice::middle(&c.short.power(&noise));
        c.breath = voice::breath(&noise, &heard, &centre, s);
        let level = masks::level(&c.long.power(&rest));
        c.tones = masks::held(&level, s.hold);
        masks::soften(&mut c.tones);
        step().then_some(c)
    }
    /// The masks of what holds on, of the bass in it, and of the hits.
    fn steady(&self, x: &[[f32; 2]], s: &Sizes) -> Round {
        let level = masks::level(&self.long.power(x));
        let mut held = masks::held(&level, s.hold);
        masks::soften(&mut held);
        let mut tones = level;
        for (v, m) in tones.data.iter_mut().zip(&held.data) {
            *v *= m;
        }
        let mut low = bass::mask(&tones, s, self.long.n);
        for (v, m) in low.data.iter_mut().zip(&held.data) {
            *v *= m;
        }
        let loose = without(x, &self.long.through(x, &[&held]).remove(0));
        let level = masks::level(&self.short.power(&loose));
        let mut hits = masks::held(&level, s.strike);
        let (a, b) = (
            s.bin(BODY.0 as f64, self.short.n),
            s.bin(BODY.1 as f64, self.short.n),
        );
        for t in 0..hits.steps() {
            for (k, m) in hits.row_mut(t).iter_mut().enumerate() {
                let body = 1. - rise(k as f32, a as f32, b as f32);
                *m = (1. - *m).max(body);
            }
        }
        masks::soften(&mut hits);
        Round {
            held,
            bass: low,
            hits,
            voice: Grid::default(),
        }
    }
    /// Drums and bass of a sound.
    fn low(&self, x: &[[f32; 2]], r: &Round) -> (Sound, Sound) {
        let mut both = self.long.through(x, &[&r.held, &r.bass]);
        let bass = both.remove(1);
        let loose = without(x, &both.remove(0));
        (self.short.through(&loose, &[&r.hits]).remove(0), bass)
    }
    fn sing(&self, x: &[[f32; 2]], s: &Sizes) -> (Grid, Vec<voice::Sung>) {
        let power = self.sung.power(x);
        let (level, centre) = (masks::level(&power), voice::middle(&power));
        let sung = voice::track(&level, &centre, s);
        let mut mask = voice::mask(&level, &centre, &sung, s);
        masks::soften(&mut mask);
        (mask, sung)
    }
    /// Put a sound through the masks. The parts add up to it but for rounding.
    pub fn part(&self, x: &[[f32; 2]]) -> [Sound; PARTS] {
        let mut voice: Sound = vec![];
        let mut last = None;
        for r in &self.rounds {
            let clean = match voice.is_empty() {
                true => x.to_vec(),
                false => without(x, &voice),
            };
            let (drums, bass) = self.low(&clean, r);
            let left = without(&without(x, &drums), &bass);
            voice = self.sung.through(&left, &[&r.voice]).remove(0);
            last = Some((drums, bass));
        }
        let (mut drums, bass) = last.unwrap_or_default();
        let mut rest = without(&without(&without(x, &drums), &bass), &voice);
        for from in [&mut drums, &mut rest] {
            let breath = self.short.through(from, &[&self.breath]).remove(0);
            *from = without(from, &breath);
            add(&mut voice, &breath);
        }
        let held = self.long.through(&rest, &[&self.tones]).remove(0);
        let loose = without(&rest, &held);
        [drums, bass, voice, held, loose]
    }
}
