// SPDX-License-Identifier: GPL-3.0-or-later
//! Zones as earlier builds played them, line by line. Whatever a project of
//! theirs can hold has to sound the same to the last bit.
use super::*;
use crate::audio::instruments::{dsp::Noise, voices::still};
use crate::audio::instruments::{Kind, Patch};

#[derive(Clone)]
struct Old {
    zone: usize,
    tape: Tape,
    amp: Env,
    shaper: Env,
    lfo: Lfo,
    filter: Filter,
    velocity: f32,
    speed: f64,
    gain: [f32; 2],
    /// Level and pan of the zone at both ends of this tick.
    side: [[f32; 2]; 2],
    frame: usize,
}
impl Voice for Old {
    type Set = Set;
    fn new(set: &Set, _: &Program, s: &Start) -> Self {
        let zone = s.layer as usize;
        let mut tape = Tape::default();
        let mut side = [1.; 2];
        if let Some(z) = set.zones.get(zone) {
            let late = set.start + set.start_velocity * (1. - s.velocity) * 0.25;
            let room = z.repeat.map_or(z.end, |r| r.0) - z.start;
            tape.at = z.start as f64 + (room as f64 * late.min(0.99) as f64).floor();
            side = z.side();
        }
        Self {
            zone,
            tape,
            amp: Env::default(),
            shaper: Env::default(),
            lfo: Lfo::new(&set.slow, s.when(), hash(s.seed, 100)),
            filter: Filter::default(),
            velocity: s.velocity,
            speed: 1.,
            gain: [0.; 2],
            side: [side; 2],
            frame: 0,
        }
    }
    fn release(&mut self, _: &Set, _: &Program) {
        self.amp.release();
        self.shaper.release();
    }
    fn skip(&mut self, set: &Set, _: &Program, frames: u64) {
        let n = frames as f32;
        self.amp.skip(&set.amp.0, n);
        self.shaper.skip(&set.shaper.0, n);
        self.lfo.next(&set.slow, n);
        if let Some(z) = set.zones.get(self.zone) {
            self.tape.advance(&z.reel(), frames as f64 * self.speed);
        }
    }
    fn look(&mut self, set: &Set, _: &Program, m: &Mods) {
        let Some(z) = set.zones.get(self.zone) else {
            return;
        };
        let mut waste = [0f32; TICK];
        let lfo = self.lfo.next(&set.slow, TICK as f32);
        let env = self.shaper.level() * lerp(1., self.velocity, set.shaper.1);
        self.shaper.fill(&set.shaper.0, &mut waste);
        let pitch = m.pitch + lfo * set.to_pitch;
        self.speed = set.speed(z, pitch);
        let octaves = env * set.tone.envelope
            + lfo * set.to_cutoff
            + m.pressure * set.pressure_cutoff
            + m.timbre * set.timbre_cutoff
            + (pitch - 60.) / 12. * set.tone.track;
        let cutoff = (set.tone.cutoff * octaves.xexp2()).clamp(16., 20_000.);
        let tone = &set.tone;
        self.filter
            .tune(tone.mode, cutoff, tone.resonance, tone.drive);
        let gain = set.level
            * lerp(1., self.velocity, set.amp.1)
            * (1. + m.pressure * set.pressure_level)
            * (1. - set.to_level * (0.5 - 0.5 * lfo));
        self.gain = [if self.frame == 0 { gain } else { self.gain[1] }, gain];
        self.side = [self.side[1], z.side()];
        self.frame = 0;
    }
    fn render(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]]) {
        let z = set.zones.get(self.zone);
        let Some((z, wave)) = z.and_then(|z| Some((z, p.waves.get(z.sample as usize)?))) else {
            return;
        };
        self.tape.play(wave, &z.reel(), self.speed, out);
        self.filter.run(out);
        let mut env = [0f32; TICK];
        self.amp.fill(&set.amp.0, &mut env[..out.len()]);
        let [a, b] = self.gain;
        for (i, (y, e)) in out.iter_mut().zip(env).enumerate() {
            let gain = e * lerp(a, b, (self.frame + i) as f32 / TICK as f32);
            let t = (self.frame + i) as f32 / TICK as f32;
            let side = [0, 1].map(|c| lerp(self.side[0][c], self.side[1][c], t));
            *y = [y[0] * gain * side[0], y[1] * gain * side[1]];
        }
        self.frame += out.len();
    }
}
impl Set {
    /// Frames a zone lasts at the lowest pitch it can be bent to.
    fn old_length(&self, z: &Zone, key: u8, lowest: f32) -> u64 {
        if z.repeat.is_some() {
            return u64::MAX;
        }
        let low = key as f32 + lowest.min(0.) - self.to_pitch.abs() - self.rules.bend;
        ((z.end - z.start) as f64 / self.speed(z, low)).ceil() as u64 + REACH as u64
    }
    fn old_layers(
        &self,
        waves: &[Wave],
        key: u8,
        velocity: f32,
        turn: &mut u32,
        lowest: f32,
        out: &mut [Layer; LAYERS],
    ) -> usize {
        let velocity = (velocity * 127.).round().clamp(1., 127.) as u8;
        let mine = || {
            let all = self.zones.iter().enumerate();
            all.filter(|(_, z)| z.holds(key, velocity) && (z.sample as usize) < waves.len())
        };
        let turns = mine().map(|(_, z)| z.turn as u32).max().unwrap_or(0);
        let now = if turns > 0 {
            *turn = turn.wrapping_add(1);
            (turn.wrapping_sub(1) % turns + 1) as u8
        } else {
            0
        };
        let mut n = 0;
        for (i, z) in mine().filter(|(_, z)| z.turn == 0 || z.turn == now) {
            if n == 4 {
                break;
            }
            out[n] = Layer {
                index: i as u16,
                choke: 0,
                // A loop would never end by itself.
                once: z.once && z.repeat.is_none(),
                most: self.old_length(z, key, lowest),
                ring: self.ring(0),
                ..Layer::default()
            };
            n += 1;
        }
        n
    }
}

fn draw(n: &mut Noise) -> f32 {
    n.white() * 0.5 + 0.5
}
/// Settings and zones that an earlier build could have saved.
fn drawn(n: &mut Noise) -> Patch {
    let mut p = Patch::new(Kind::Sampler);
    let layout = Kind::Sampler.layout();
    for i in 0..layout.len() {
        if !Kind::Sampler.added(&layout.id(i)) && draw(n) < 0.5 {
            p.put(i, layout.param(i).plain(draw(n)));
        }
    }
    p.set("play.level", -6.);
    for i in 0..1 + (draw(n) * 7.) as usize {
        let part = |n: &mut Noise, most: f32| (draw(n) * most) as u64;
        let mut z = Zone::new(format!("{i}"), 0, 20_000, 40 + part(n, 40.) as u8);
        z.low = part(n, 70.) as u8;
        z.high = (z.low + part(n, 60.) as u8).min(127);
        z.soft = 1 + part(n, 60.) as u8;
        z.loud = (z.soft + part(n, 100.) as u8).min(127);
        z.turn = part(n, 4.) as u8;
        z.cents = part(n, 200.) as i16 - 100;
        (z.start, z.end) = (part(n, 4_000.), 12_000 + part(n, 8_000.));
        if draw(n) < 0.6 {
            let a = z.start + 1_000 + part(n, 4_000.);
            z.repeat = Some((a, a + 200 + part(n, 3_000.)));
            let (a, b) = z.repeat.unwrap();
            z.fade = part(n, Zone::room(z.start, a, b) as f32);
        }
        z.gain = part(n, 20.) as f32 - 14.;
        z.pan = draw(n) * 2. - 1.;
        z.once = draw(n) < 0.3;
        assert!(z.valid());
        p.zones.push(z);
    }
    p
}

#[test]
fn zones_of_earlier_builds_sound_the_same_to_the_bit() {
    let mut n = Noise::new(77);
    let wave: Vec<f32> = (0..40_000).map(|_| n.white() * 0.5).collect();
    let mut voices = 0;
    for round in 0..120 {
        let patch = drawn(&mut n);
        // They wrote nothing that they could not read.
        let text = serde_json::to_string(&patch).unwrap();
        for new in ["way", "turned", "marks", "own", "motion.", "more."] {
            assert!(!text.contains(new), "{new} in {text}");
        }
        assert_eq!(serde_json::from_str::<Patch>(&text).unwrap(), patch);
        let waves = vec![Wave::Memory(wave.clone().into())];
        let p = Program::new(&patch, waves, round, 120).unwrap();
        let super::super::Set::Sampler(set) = &p.set else {
            unreachable!()
        };
        let mut turns = [0; 2];
        for hit in 0..12 {
            let (key, velocity) = ((draw(&mut n) * 127.) as u8, draw(&mut n));
            let mut layers = [[Layer::default(); LAYERS]; 2];
            let [a, b] = &mut layers;
            let old = set.old_layers(&p.waves, key, velocity, &mut turns[0], 0., a);
            let new = {
                let lot = super::Lot {
                    turn: &mut turns[1],
                    picks: &mut [],
                    chance: 0.4,
                    draw: 0,
                };
                set.layers(&p.waves, (key, velocity), lot, 0., false, b)
            };
            assert_eq!((old, turns[0]), (new, turns[1]));
            for (a, b) in layers[0].iter().zip(&layers[1]).take(old) {
                assert_eq!((a.index, a.choke, a.once), (b.index, b.choke, b.once));
                assert_eq!((a.most, a.ring, b.fixed), (b.most, b.ring, false));
                let start = Start {
                    place: [0, 1],
                    key,
                    channel: 0,
                    layer: a.index,
                    part: 0,
                    hushed: 0.,
                    tag: 0,
                    velocity,
                    seed: hit,
                    time: hit as u64 * 1_000,
                    beats: None,
                    from: key as f32,
                    glide: 0.,
                    alone: true,
                    curves: still(),
                    carry: Default::default(),
                    wheels: [0.; 5],
                    left: a.most,
                };
                let (mut x, mut y) = (Old::new(set, &p, &start), Sound::new(set, &p, &start));
                for tick in 0..700 {
                    if tick == 400 {
                        x.release(set, &p);
                        y.release(set, &p);
                    }
                    if tick == 500 {
                        x.skip(set, &p, 1_600);
                        y.skip(set, &p, 1_600);
                    }
                    let mods = Mods {
                        pitch: key as f32 + draw(&mut n) * 0.2,
                        pressure: 0.3,
                        timbre: -0.2,
                        velocity,
                        key,
                    };
                    x.look(set, &p, &mods);
                    y.look(set, &p, &mods);
                    let mut out = [[[0f32; 2]; TICK]; 2];
                    let cut = (draw(&mut n) * TICK as f32) as usize;
                    let [a, b] = &mut out;
                    for part in [0..cut, cut..TICK] {
                        x.render(set, &p, &mut a[part.clone()]);
                        y.render(set, &p, &mut b[part]);
                    }
                    let bits = |x: &[[f32; 2]; TICK]| x.map(|y| y.map(f32::to_bits));
                    assert_eq!(bits(&out[0]), bits(&out[1]), "round {round} tick {tick}");
                }
                voices += 1;
            }
        }
    }
    assert!(voices > 200, "{voices}");
}
