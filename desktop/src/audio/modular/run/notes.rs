// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes and controllers that come in and go out, second part.
use super::{
    super::engine::{Said, Saying},
    *,
};

/// Frames between two looks at how a sounding note moves, and at a controller.
const LOOK: u64 = 64;

/// Send, as far as there is room.
fn say(said: &mut Vec<Said>, s: Said) {
    if said.len() < said.capacity() {
        said.push(s);
    }
}
/// Whether a setting lets this channel through.
fn hears(setting: f32, channel: u8) -> bool {
    setting == 0. || setting as u8 == channel + 1
}

impl Proc {
    pub(super) fn talk(&mut self, io: &Io, out: &mut [Buf]) {
        let r = io.a..io.b;
        let x = io.x;
        let p = &self.p;
        let c = &mut self.cells[io.slot];
        let lane = io.lane;
        match self.kind {
            Kind::NoteGain => out[0][r.clone()].copy_from_slice(&lane.gain[r]),
            Kind::NoteIn => {
                let heard = hears(p[0], lane.channel);
                for i in r.clone() {
                    out[0][i] = if heard { lane.gate[i] } else { 0. };
                }
                let [_, pressure, timbre, pan] = &lane.touch;
                let all = [
                    (2, &lane.pitch),
                    (8, pressure),
                    (10, timbre),
                    (12, &lane.gain),
                    (14, pan),
                ];
                for (k, from) in all {
                    out[k][r.clone()].copy_from_slice(&from[r.clone()]);
                }
                out[4][r.clone()].fill(lane.velocity);
                out[6][r].fill(lane.channel as f32 + 1.);
            }
            Kind::KeyGate => {
                let key = p[0] as usize & 127;
                let v = io.board.velocity[key];
                let on = v > 0 && hears(p[1], io.board.channel[key]);
                if on {
                    c.level = v as f32 / 127.;
                }
                out[0][r.clone()].fill(gate(on));
                out[2][r].fill(c.level);
            }
            Kind::KeysHeld => {
                let held = || (0..128).filter(|&k| io.board.velocity[k] > 0);
                let count = held().count();
                if let (Some(low), Some(high)) = (held().next(), held().next_back()) {
                    // They stay once all keys are up.
                    c.hold = [low, high].map(|k| (k as f32 - 60.) / 12.);
                }
                out[0][r.clone()].fill(count as f32);
                out[2][r.clone()].fill(gate(count > 0));
                out[4][r.clone()].fill(c.hold[0]);
                out[6][r].fill(c.hold[1]);
            }
            Kind::ControlIn => {
                let row = &io.board.control[p[1] as usize];
                let v = row[p[0] as usize & 127] as f32 / 127.;
                let to = if p[3] > 0. { v * 2. - 1. } else { v };
                let k = reach(p[2]);
                for i in r {
                    c.level = if c.attack {
                        c.level + (to - c.level) * k
                    } else {
                        to
                    };
                    if (to - c.level).abs() < 1e-6 {
                        c.level = to;
                    }
                    c.attack = true;
                    out[0][i] = c.level;
                }
            }
            Kind::ControlOut => {
                for i in r {
                    let at = io.now.moment(i);
                    if c.n[1] == 1 && !at.is_multiple_of(LOOK) {
                        continue;
                    }
                    let v = x[0][0][i];
                    let v = if p[3] > 0. { (v + 1.) * 0.5 } else { v };
                    let value = (v.clamp(0., 1.) * 127.).round() as i32;
                    if c.n[1] == 0 || c.n[0] != value {
                        (c.n[0], c.n[1]) = (value, 1);
                        let what = Saying::Control {
                            channel: p[1] as u8,
                            cc: p[0] as u8 & 127,
                            value: value as u8,
                        };
                        let said = Said {
                            at,
                            node: self.id,
                            slot: 0,
                            what,
                        };
                        say(&mut self.said, said);
                    }
                }
            }
            Kind::NoteOut => {
                for i in r {
                    let at = io.now.moment(i);
                    let mut tell = |what| {
                        let said = Said {
                            at,
                            node: self.id,
                            slot: io.slot as u8,
                            what,
                        };
                        say(&mut self.said, said);
                    };
                    let edge = c.opened(x[0][0][i]);
                    if c.attack && (edge || !c.gate) {
                        c.attack = false;
                        tell(Saying::Off);
                    }
                    let key = x[1][0][i] * 12. + 60.;
                    let feel = |key: f32| {
                        [
                            (x[1][0][i] * 12. + 60. - key) * 100.,
                            x[4][0][i].clamp(0., 1.),
                            x[5][0][i].clamp(-1., 1.),
                            x[6][0][i].clamp(0., 4.),
                            x[7][0][i].clamp(-1., 1.),
                        ]
                    };
                    let there = (0. ..=127.).contains(&key.round());
                    // A voice that only fades out begins nothing new.
                    if edge && there && !(self.voiced && lane.over) {
                        let key = key.round();
                        let channel = match x[3][0][i].round() {
                            n if n >= 1. => (n as u8).min(16) - 1,
                            _ if self.voiced => lane.channel,
                            _ => 0,
                        };
                        let velocity = (x[2][0][i].clamp(0., 1.) * 127.).round().max(1.);
                        let feel = feel(key);
                        c.k[..5].copy_from_slice(&feel);
                        (c.level, c.attack) = (key, true);
                        tell(Saying::On {
                            key: key as u8,
                            velocity: velocity as u8,
                            channel,
                            feel,
                            follows: (self.keyed && self.voiced).then_some(lane.key),
                        });
                    } else if c.attack && at.is_multiple_of(LOOK) {
                        for (lane, now) in feel(c.level).into_iter().enumerate() {
                            let step = if lane == 0 { 1. } else { 0.002 };
                            if (now - c.k[lane]).abs() >= step {
                                c.k[lane] = now;
                                tell(Saying::Move {
                                    lane: lane as u8,
                                    value: now,
                                });
                            }
                        }
                    }
                }
            }
            // A value that others may follow one day: `Engine::offered`.
            _ => one(io, out, |x| x),
        }
    }
}
