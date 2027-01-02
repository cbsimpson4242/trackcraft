// SPDX-License-Identifier: GPL-3.0-or-later
//! What a module does, as curves worked out from its own parameters by the
//! code that processes its sound wherever there is any to share. The screen
//! only has to draw them.
use super::{
    bands, blur, catalog, clipper, colour, contour, dynamics, echoes, eq, filters,
    kit::{choice, on},
    mids, offset, passive, place, rotary, spectral, tones, tools, tracker, vocoder, volts, *,
};

/// Lowest and highest frequency of every response.
pub const RANGE: (f32, f32) = (20., 20_000.);

/// A place that can be dragged: what moving across and up changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    pub x: f32,
    pub y: f32,
    pub across: Option<usize>,
    pub up: Option<usize>,
    /// What the wheel and the plus and minus keys change.
    pub wide: Option<usize>,
    pub on: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Picture {
    /// Gain in decibels over frequency, evenly spaced by pitch.
    Response {
        curves: Vec<Vec<f32>>,
        range: (f32, f32),
        /// Vertical lines, such as crossovers, in hertz.
        lines: Vec<f32>,
    },
    /// Output over input, both in decibels from `low` to zero.
    Levels { curve: Vec<f32>, low: f32 },
    /// Output over input from minus to plus full scale. The other curve is that of the right side, or of quiet sound.
    Shape {
        curve: Vec<f32>,
        other: Option<Vec<f32>>,
        top: f32,
    },
    /// Repeats: time in milliseconds, level and side.
    Echoes {
        taps: Vec<(f32, f32, f32)>,
        span: f32,
    },
    /// Level in decibels over time in seconds.
    Decay { curves: Vec<Vec<f32>>, seconds: f32 },
    /// One or two waves between minus and plus one, over time in seconds.
    Wave { curves: Vec<Vec<f32>>, seconds: f32 },
    /// Where partials at the first frequencies end up.
    Shift { from: Vec<f32>, to: Vec<f32> },
    /// Share of the input's sides in each output: LL, RL, LR, RR.
    Field([f32; 4]),
    /// How far a signal is moved in milliseconds, how far it should be, and
    /// how much earlier it could be.
    Offset { moved: f32, wanted: f32, room: f32 },
    /// A pad with four corners, and where its point is.
    Pad { x: f32, y: f32 },
    /// The parts of a split and how many modules each holds.
    Parts(Vec<(String, usize)>),
    /// Knobs side by side, and nothing for those that do nothing.
    Bars(Vec<Option<f32>>),
    /// Drawn from the live signal alone.
    Live,
}

fn sweep(points: usize, f: impl Fn(f64) -> f64) -> Vec<f32> {
    let (low, high) = (RANGE.0 as f64, RANGE.1 as f64);
    (0..points)
        .map(|i| f(low * (high / low).powf(i as f64 / (points - 1) as f64)) as f32)
        .collect()
}
fn line(points: usize, from: f32, to: f32, f: impl Fn(f32) -> f32) -> Vec<f32> {
    (0..points)
        .map(|i| f(from + (to - from) * i as f32 / (points - 1) as f32))
        .collect()
}
impl Svf {
    /// Gain in decibels, from the coefficients in use.
    fn db(&self, hz: f64, rate: Rate) -> f64 {
        let [a, b, _] = self.a.map(f64::from);
        let g = b / a;
        // From a = 1 / (1 + g (g + k)).
        let k = (1. / a - 1.) / g - g;
        let t = (std::f64::consts::PI * hz / rate.f64()).tan() / g;
        let [m0, m1, m2] = self.m.map(f64::from);
        // Band and low outputs over 1 + jkt - t^2.
        let (dr, di) = (1. - t * t, k * t);
        let (nr, ni) = (m0 * dr + m2, m0 * di + m1 * t);
        20. * (nr.hypot(ni) / dr.hypot(di)).max(1e-10).log10()
    }
}

/// Curves for one module at a tempo, at the rate of files.
#[cfg(test)]
pub fn picture(m: &Module, bpm: f64, points: usize) -> Picture {
    picture_at(m, bpm, points, Rate::FILE)
}
/// Curves for one module at a tempo, in an engine at a rate.
pub fn picture_at(m: &Module, bpm: f64, points: usize, rate: Rate) -> Picture {
    let p = &m.params;
    let n = points.max(2);
    let levels = |low: f32, f: &dyn Fn(f32) -> f32| Picture::Levels {
        curve: line(n, low, 0., |x| x + f(x)),
        low,
    };
    let shapes = |f: &dyn Fn(f32) -> f32, other: Option<&dyn Fn(f32) -> f32>| {
        let curve = line(n, -1., 1., f);
        let other = other.map(|f| line(n, -1., 1., f));
        let all = curve.iter().chain(other.iter().flatten());
        let top = all.fold(0f32, |a, v| a.max(v.abs()));
        Picture::Shape {
            curve,
            other,
            top: top.max(1.),
        }
    };
    let shape = |f: &dyn Fn(f32) -> f32| shapes(f, None);
    let filter = |f: &dyn Fn(&mut Svf)| {
        let mut svf = Svf::default();
        f(&mut svf);
        svf
    };
    // A slow movement: its value over a few of its own cycles.
    let motion = |hz: f32, wave: &dyn Fn(f32, usize) -> f32| {
        let seconds = 2. / hz.max(0.01);
        Picture::Wave {
            curves: (0..2)
                .map(|side| line(n, 0., 2., |t| wave(t, side)))
                .collect(),
            seconds,
        }
    };
    let turn = |t: f32| (std::f32::consts::TAU * t).sin();
    // Cycles in a second of what sweeps.
    let speed = || match fx::pace::length(m.kind, p) {
        Some(beats) => bpm as f32 / 60. / beats,
        None => p[1],
    };
    match m.kind {
        Kind::EqPlus => {
            let c = eq::Curve::new(p, rate);
            let mut views = vec![eq::View::First];
            if c.divided() {
                views.push(eq::View::Second);
            }
            Picture::Response {
                curves: views
                    .into_iter()
                    .map(|v| sweep(n, |hz| c.db(v, hz)))
                    .collect(),
                range: (-24., 24.),
                lines: vec![],
            }
        }
        Kind::Lowpass | Kind::Bandpass | Kind::Highpass => {
            let svf = filter(&|f| f.pass(rate, m.kind, p[1], p[2]));
            Picture::Response {
                curves: vec![sweep(n, |hz| svf.db(hz, rate))],
                range: (-36., 24.),
                lines: vec![],
            }
        }
        Kind::Eq => {
            let bands = [
                filter(&|f| f.shelf(rate, false, p[1], p[2], p[3])),
                filter(&|f| f.bell(rate, p[4], p[5], p[6])),
                filter(&|f| f.shelf(rate, true, p[7], p[8], p[9])),
            ];
            Picture::Response {
                curves: vec![sweep(n, |hz| bands.iter().map(|b| b.db(hz, rate)).sum())],
                range: (-24., 24.),
                lines: vec![],
            }
        }
        Kind::Split if m.routing == Routing::Bands => {
            let low = filter(&|f| f.pass(rate, Kind::Lowpass, p[1], 0.5));
            // The high band is what the low one leaves: 1 - L.
            let g = (std::f64::consts::PI * p[1] as f64 / rate.f64()).tan();
            let high = |hz: f64| {
                let t = (std::f64::consts::PI * hz / rate.f64()).tan() / g;
                let (dr, di) = (1. - t * t, 2. * t);
                20. * ((dr - 1.).hypot(di) / dr.hypot(di)).max(1e-10).log10()
            };
            Picture::Response {
                curves: vec![sweep(n, |hz| low.db(hz, rate)), sweep(n, high)],
                range: (-36., 6.),
                lines: vec![p[1]],
            }
        }
        Kind::Multiband => {
            let f = dynamics::crossings(p);
            let count = 3 + choice(p[1]).min(1);
            let linear = choice(p[2]) == 1;
            // Gain under a crossover, or over it.
            let edge = |f: f32, hz: f64, over: bool| {
                if linear {
                    // Long symmetric filters turn within some fifty hertz.
                    let t = (hz - f as f64) / 18. * if over { -1. } else { 1. };
                    return 20. * (0.5 - 0.5 * t.tanh()).max(1e-4).log10();
                }
                let warp = |hz: f64| (std::f64::consts::PI * hz / rate.f64()).tan();
                let x = warp(hz) / warp(f as f64);
                let x = if over { 1. / x } else { x };
                -20. * (1. + x.powi(4)).log10()
            };
            let band = |b: usize, hz: f64| {
                let mut db = 0.;
                if b + 1 < count {
                    db += edge(f[b], hz, false);
                }
                if b > 0 {
                    db += edge(f[b - 1], hz, true);
                }
                let at = dynamics::FIRST + b * dynamics::STEP;
                match choice(p[at + 5]) {
                    2 => -60.,
                    3 => db,
                    _ => db + p[at + 4] as f64,
                }
            };
            Picture::Response {
                curves: (0..count).map(|b| sweep(n, |hz| band(b, hz))).collect(),
                range: (-36., 18.),
                lines: f[..count - 1].to_vec(),
            }
        }
        Kind::FreqSplit => {
            let f = spectral::crossings(p);
            let deal = spectral::Deal::new(p, p[m.kind.first() + 1]);
            let count = spectral::chains(p);
            let curves = (0..count)
                .map(|b| {
                    sweep(n, |hz| {
                        let share = match &deal {
                            Some(deal) => deal.shares((hz as f32).log2())[b],
                            None => spectral::share(hz as f32, b, &f[..count - 1], p[4]),
                        };
                        20. * (share as f64).max(1e-4).log10()
                    })
                })
                .collect();
            Picture::Response {
                curves,
                range: (-48., 6.),
                // Bands that take turns go by the first three alone.
                lines: match choice(p[m.kind.first()]) {
                    0 => f[..count - 1].to_vec(),
                    _ => f[..3].to_vec(),
                },
            }
        }
        Kind::DeEsser => {
            let split = choice(p[6]) == 0;
            let hz = p[1] as f64;
            Picture::Response {
                curves: vec![sweep(n, |x| {
                    let deep = -p[3] as f64;
                    if !split {
                        return deep;
                    }
                    let g = 10f64.powf(deep / 20.);
                    let x = (x / (hz * 0.8)).powi(4);
                    10. * ((1. + g * g * x) / (1. + x)).log10()
                })],
                range: (-36., 6.),
                lines: vec![p[1]],
            }
        }
        Kind::Amp => {
            let which = choice(p[10]);
            let tone = colour::tone(p, rate);
            Picture::Response {
                curves: vec![sweep(n, |hz| tone(hz) + colour::cabinet(which, hz))],
                range: (-48., 24.),
                lines: vec![],
            }
        }
        Kind::Vocoder => {
            let count = vocoder::count(p);
            Picture::Response {
                curves: vec![],
                range: (-60., 0.),
                lines: (0..count).map(|i| vocoder::centre(p, i)).collect(),
            }
        }
        Kind::Compressor => levels(-60., &|x| {
            let over = x - p[1];
            let knee = p[5].max(1e-3);
            let over = if 2. * over <= -knee {
                0.
            } else if 2. * over < knee {
                (over + knee / 2.).powi(2) / (2. * knee)
            } else {
                over
            };
            p[6] - over * (1. - 1. / p[2])
        }),
        Kind::CompPlus => levels(-60., &|x| {
            dynamics::gain(m.kind, p, x) + dynamics::makeup(p)
        }),
        Kind::UpDown => levels(-90., &|x| dynamics::gain(m.kind, p, x) + p[10]),
        Kind::Expander => levels(-80., &|x| dynamics::gain(m.kind, p, x) + p[8]),
        Kind::Gate => levels(-80., &|x| if x >= p[1] { 0. } else { p[3] }),
        Kind::Limiter | Kind::TruePeak => levels(-48., &|x| (x + p[1]).min(p[0]) - x),
        Kind::Drive => shape(&|x| (x * amp(p[1])).tanh() * amp(p[2])),
        Kind::Saturator => shape(&|x| colour::saturate(p, x) * amp(p[5])),
        Kind::Folder => shape(&|x| colour::fold(p, x) * amp(p[5])),
        Kind::Crusher => shape(&|x| {
            let gate = p[fx::crush::GATE];
            if gate > fx::crush::OPEN && 20. * x.abs().max(1e-6).log10() < gate {
                return 0.;
            }
            fx::crush::level(p, x, 0.) * amp(p[4])
        }),
        Kind::DelayPlus | Kind::DualDelay | Kind::PingPong | Kind::FourTap => {
            let (taps, span) = repeats(m, bpm, rate);
            Picture::Echoes { taps, span }
        }
        Kind::Echo => {
            let mut ms = if on(p[2]) {
                fx::division(p[3]) * 60_000. / bpm as f32
            } else {
                p[1]
            };
            while ms > 4000. {
                ms /= 2.;
            }
            let ms = ms.max(m.least_round(rate).unwrap_or(0.) as f32);
            let taps = (1..=64)
                .map(|k| {
                    let side = if p[7] > 0. {
                        p[7] * if k % 2 == 1 { -1. } else { 1. }
                    } else {
                        0.
                    };
                    (ms * k as f32, p[4].powi(k - 1), side)
                })
                .take_while(|t| t.1 > 0.01)
                .collect();
            Picture::Echoes {
                taps,
                span: ms * 8.,
            }
        }
        Kind::Reverb => {
            // The longest comb and its feedback.
            let seconds = 3. * rate.of(1700) as f32 / rate.f32() / -(0.7 + 0.28 * p[1]).log10();
            let late = p[3] / 1000.;
            decay(n, late, &[seconds, seconds * (1. - 0.6 * p[2])])
        }
        Kind::ReverbPlus => {
            let high = p[3] * (1. - 0.93 * p[4]);
            decay(n, p[1] / 1000., &[p[3], high, p[3] * p[6]])
        }
        Kind::Convolver => {
            let h = impulse::shape(m);
            let frames = (h.len() / 2).max(1);
            let seconds = frames as f32 / impulse::OWN;
            let top = h.iter().fold(1e-9f32, |a, v| a.max(v.abs()));
            let curve = (0..n)
                .map(|i| {
                    let from = i * frames / n;
                    let to = ((i + 1) * frames / n).max(from + 1);
                    let part = h.get(from * 2..to * 2).unwrap_or(&[]);
                    let peak = part.iter().fold(0f32, |a, v| a.max(v.abs()));
                    (20. * (peak / top).max(1e-4).log10()).max(-72.)
                })
                .collect();
            Picture::Decay {
                curves: vec![curve],
                seconds,
            }
        }
        Kind::Resonator => {
            let partials = (0..echoes::VOICES).filter(|i| p[9 + i * 2] > -59.9);
            let lines: Vec<f32> = partials.map(|i| echoes::pitch(p, i)).collect();
            Picture::Response {
                curves: vec![],
                range: (-60., 6.),
                lines,
            }
        }
        Kind::Chorus | Kind::Flanger | Kind::Phaser
            if m.params[m.kind.first()..][..2] != [0.; 2] =>
        {
            // Rate, depth and stereo of each.
            let (hz, depth, side) = match m.kind {
                Kind::Chorus => (speed(), p[2], p[5] * 0.25),
                Kind::Flanger => (speed(), p[2], p[5] * 0.5),
                _ => (speed(), p[5], p[8] * 0.5),
            };
            // Endless notches always go all the way.
            let endless = fx::swirl::endless(choice(p[m.kind.first() + 1]));
            let depth = if endless && m.kind != Kind::Chorus {
                1.
            } else {
                depth
            };
            let all = fx::swirl::movement(m.kind, p, side).into_iter();
            Picture::Wave {
                curves: all.map(|c| line(n, 0., 2., |t| depth * c.at(t))).collect(),
                seconds: 2. / hz.max(0.01),
            }
        }
        Kind::Chorus => motion(speed(), &|t, s| p[2] * turn(t + s as f32 * p[5] * 0.25)),
        Kind::Flanger => motion(speed(), &|t, s| p[2] * turn(t + s as f32 * p[5] * 0.5)),
        Kind::Phaser => motion(speed(), &|t, s| {
            p[5] * turn(t + s as f32 * p[8] * 0.5)
        }),
        Kind::Tremolo => motion(speed(), &|t, s| {
            let bend = 0.01 + 12. * p[5] * p[5];
            let wave = (turn(t + 0.25 + s as f32 * p[6] * 0.5) * bend).tanh() / bend.tanh();
            1. - 2. * p[4] * (0.5 - 0.5 * wave)
        }),
        Kind::Rotary => {
            let hz = rotary::speed(p);
            motion(hz.max(0.1), &|t, s| {
                let t = if hz > 0. { t } else { 0. };
                let side = [-0.25, 0.25][s] * p[10];
                p[9] * turn(t + 0.25 + side)
            })
        }
        Kind::RingMod => motion(p[1], &|t, s| {
            let wave = turn(t + s as f32 * p[3] * 0.25);
            wave + (0.5 - 0.5 * wave) * p[2]
        }),
        Kind::Tone => {
            let (curve, seconds) = signal(p, n);
            Picture::Wave {
                curves: vec![curve],
                seconds,
            }
        }
        Kind::Transient => {
            // A hit and its tail, before and after.
            let hit = |t: f32| (-t * 5.).exp();
            let shaped = |t: f32| {
                let onset = (-t * 40.).exp();
                let tail = (t * 1.5).min(1.);
                hit(t) * amp(p[1] * onset + p[2] * tail * 0.6 + p[3])
            };
            let curve = line(n, 0., 1., shaped);
            let top = curve.iter().fold(1f32, |a, v| a.max(*v));
            Picture::Wave {
                curves: vec![
                    curve.into_iter().map(|v| v / top).collect(),
                    line(n, 0., 1., |t| hit(t) / top),
                ],
                seconds: 1.,
            }
        }
        Kind::Pitch | Kind::PitchPlus | Kind::FreqShift => {
            let from: Vec<f32> = (1..=8).map(|h| 220. * h as f32).collect();
            let to = from.iter().map(|hz| {
                if m.kind == Kind::FreqShift {
                    (hz + fx::shift::hertz(p, bpm) as f32).abs()
                } else {
                    hz * ((p[1] + p[2] / 100.) / 12.).exp2()
                }
            });
            Picture::Shift {
                to: to.collect(),
                from,
            }
        }
        Kind::Gain | Kind::Tool | Kind::Stereo => Picture::Field(field(m)),
        Kind::Isolator | Kind::BandSplit | Kind::TwoWay => {
            let count = if m.kind == Kind::TwoWay { 2 } else { 3 };
            let levels = if m.kind == Kind::Isolator {
                bands::gains(p).map(f64::from)
            } else {
                [1.; 3]
            };
            let db = |b: usize, hz: f64| {
                20. * (bands::shape(m.kind, p, b, hz, rate) * levels[b])
                    .max(1e-4)
                    .log10()
            };
            Picture::Response {
                curves: (0..count).map(|b| sweep(n, |hz| db(b, hz))).collect(),
                range: (-48., 15.),
                lines: bands::crossings(m.kind, p)[..count - 1].to_vec(),
            }
        }
        Kind::Tilt | Kind::Emphasis => {
            let db = tones::curve(m.kind, p, rate);
            Picture::Response {
                curves: vec![sweep(n, db)],
                range: (-24., 24.),
                lines: vec![],
            }
        }
        Kind::Ladder => Picture::Response {
            curves: vec![sweep(n, |hz| {
                let (re, im) = filters::ladder_at(hz, p[1], p[2], choice(p[4]), rate);
                20. * re.hypot(im).max(1e-6).log10()
            })],
            range: (-36., 24.),
            lines: vec![],
        },
        Kind::FilterPair => Picture::Response {
            curves: vec![sweep(n * 2, |hz| filters::pair_db(p, hz, rate))],
            range: (-36., 24.),
            lines: vec![],
        },
        Kind::Comb => Picture::Response {
            curves: vec![sweep(n * 4, |hz| filters::comb_db(p, hz, rate))],
            range: (-36., 24.),
            lines: vec![],
        },
        Kind::Contour => {
            let heard = contour::Curve::new(p);
            let drawn = [0, 1].map(|i| contour::Curve::drawn(p, i));
            let mut curves = vec![sweep(n, |hz| heard.at(hz as f32) as f64)];
            curves.extend(drawn.map(|c| sweep(n, |hz| c.at(hz as f32) as f64)));
            Picture::Response {
                curves,
                range: (-48., 24.),
                lines: vec![],
            }
        }
        Kind::Nudge => {
            let ms = |frames: i64| frames as f32 * 1000. / rate.f32();
            Picture::Offset {
                moved: ms(place::moved(p, bpm, rate)),
                wanted: ms(place::wanted(p, bpm, rate)),
                room: ms(m.latency_at(rate) as i64),
            }
        }
        Kind::Places => Picture::Field(place::matrix(p)),
        Kind::PitchFollower => Picture::Wave {
            curves: vec![line(n, 0., 2., |t| {
                tracker::wave(choice(p[1]), t.fract() as f64, 0.004) * 0.6
            })],
            seconds: 2. / 220.,
        },
        Kind::Tuner
        | Kind::Freeze
        | Kind::Scope
        | Kind::Spectrum
        | Kind::Vector
        | Kind::Receiver
        | Kind::Plugin => Picture::Live,
        Kind::Corners => Picture::Pad { x: p[1], y: p[2] },
        Kind::Layers | Kind::Selector => {
            let layers = m.chains.iter().flatten().enumerate();
            Picture::Parts(
                layers
                    .map(|(i, l)| (l.numbered(i), l.chains.iter().map(Vec::len).sum()))
                    .collect(),
            )
        }
        Kind::Layer | Kind::Chain | Kind::MidSide | Kind::LeftRight => {
            let sizes = m.chains.iter().map(Vec::len);
            Picture::Parts(m.chain_names().into_iter().zip(sizes).collect())
        }
        Kind::HardwareFx | Kind::HardwareSynth => Picture::Live,
        Kind::MidiControl => Picture::Bars(midi_out::control::drawn(p)),
        Kind::MidiProgram => Picture::Bars(midi_out::program::drawn(p)),
        Kind::MidiSong => Picture::Bars(midi_out::program::songs(p)),
        Kind::ChannelKey => Picture::Parts(vec![("Key".into(), m.chains.iter().map(Vec::len).sum())]),
        Kind::MidiClock => {
            let (curve, seconds) = midi_out::clock::drawn(p, bpm, n);
            Picture::Wave {
                curves: vec![curve],
                seconds,
            }
        }
        Kind::VoltClock => {
            let (curve, seconds) = volts::clock::drawn(p, bpm, n);
            Picture::Wave {
                curves: vec![curve],
                seconds,
            }
        }
        // The pitch from the lowest key to the highest, and the knob from one
        // end to the other, each with its voltage.
        Kind::VoltSynth => Picture::Shape {
            curve: volts::synth::drawn(m, n),
            other: None,
            top: 1.,
        },
        Kind::VoltOut => Picture::Shape {
            curve: volts::out::drawn(p, n),
            other: None,
            top: 1.,
        },
        Kind::Blur => {
            let (curve, seconds) = blur::trail(p, n, rate);
            Picture::Decay {
                curves: vec![curve],
                seconds,
            }
        }
        Kind::Offset => {
            let [left, right] = offset::added(p);
            let other: &dyn Fn(f32) -> f32 = &|x| x + right;
            shapes(&|x| x + left, (left != right).then_some(other))
        }
        Kind::Clipper => Picture::Response {
            curves: (0..3)
                .map(|b| sweep(n, |hz| clipper::most(p, b, hz, rate)))
                .collect(),
            range: (-48., 15.),
            lines: clipper::crossings(p).to_vec(),
        },
        Kind::Passive => Picture::Response {
            curves: vec![sweep(n, passive::curve(p, rate))],
            range: (-24., 24.),
            lines: vec![],
        },
        Kind::Mids => Picture::Response {
            curves: vec![sweep(n, mids::curve(p, rate))],
            range: (-24., 24.),
            lines: vec![],
        },
        Kind::Split | Kind::HarmonicSplit | Kind::TransientSplit | Kind::LoudSplit => {
            let name = |i: usize| match (m.kind.parts().get(i), m.routing) {
                (Some(name), _) => name.to_string(),
                (None, Routing::MidSide) => ["Mid", "Side"][i.min(1)].into(),
                (None, Routing::LeftRight) => ["Left", "Right"][i.min(1)].into(),
                _ => format!("Chain {}", i + 1),
            };
            let chains = m.chains.iter().enumerate();
            Picture::Parts(chains.map(|(i, c)| (name(i), c.len())).collect())
        }
    }
}

fn decay(points: usize, late: f32, times: &[f32]) -> Picture {
    let longest = times.iter().fold(0f32, |a, v| a.max(*v));
    let seconds = late + longest;
    let curves = times
        .iter()
        .map(|time| {
            line(points, 0., seconds, |t| {
                if t < late {
                    -72.
                } else {
                    (-60. * (t - late) / time.max(0.01)).max(-72.)
                }
            })
        })
        .collect();
    Picture::Decay { curves, seconds }
}

/// Every repeat above a hundredth of the first, and a span that shows them.
fn repeats(m: &Module, bpm: f64, rate: Rate) -> (Vec<(f32, f32, f32)>, f32) {
    let p = &m.params;
    let times: Vec<f32> = m
        .rounds(bpm, rate)
        .into_iter()
        .map(|t| t as f32)
        .collect();
    let mut taps = vec![];
    // What each round leaves: all of it while the tape is held, and what the
    // loop's limiter lets through when it gains.
    let held = echoes::frozen(m.kind, p);
    let back = |n: usize| {
        let g = if held {
            1.
        } else {
            echoes::feedback(m.kind, p, n)
        };
        g.min(1.)
    };
    match m.kind {
        Kind::DualDelay => {
            let own = [(times[0], back(4)), (times[1], back(7))];
            for (side, (ms, g)) in own.into_iter().enumerate() {
                let own = if held { g } else { g * (1. - p[8]) };
                for k in 0..64 {
                    let level = own.powi(k);
                    if level < 0.01 {
                        break;
                    }
                    taps.push((ms * (k + 1) as f32, level, side as f32 * 2. - 1.));
                }
            }
        }
        Kind::FourTap if !held && (0..3).any(|t| p[echoes::tap(t)[2]] > 0.) => {
            // Every tap feeds the tape, so its repeats have repeats.
            let sends = [0, 1, 2, 3].map(|t| back(echoes::tap(t)[2]));
            let share = (0.98 / sends.iter().sum::<f32>()).min(1.);
            let mut due = vec![(0f32, 1f32)];
            let mut next = 0;
            while let Some(&(from, level)) = due.get(next) {
                next += 1;
                for (t, ms) in times.iter().enumerate() {
                    let gain = amp(p[5 + t * 4]) * level;
                    if gain > 0.0015 {
                        taps.push((from + ms, gain, p[6 + t * 4]));
                    }
                    let again = level * sends[t] * share;
                    if again > 0.05 && due.len() < 200 {
                        due.push((from + ms, again));
                    }
                }
            }
        }
        Kind::FourTap => {
            for round in 0..16 {
                let level = back(2).powi(round);
                if level < 0.01 {
                    break;
                }
                for (t, ms) in times.iter().enumerate() {
                    let gain = amp(p[5 + t * 4]) * level;
                    if gain > 0.0015 {
                        taps.push((ms + times[3] * round as f32, gain, p[6 + t * 4]));
                    }
                }
            }
        }
        kind => {
            let first = if kind == Kind::PingPong {
                1. - 2. * choice(p[5]) as f32
            } else {
                0.
            };
            for k in 0..64 {
                let level = back(4).powi(k);
                if level < 0.01 {
                    break;
                }
                let side = -first * if k % 2 == 0 { 1. } else { -1. };
                taps.push((times[0] * (k + 1) as f32, level, side));
            }
        }
    }
    let longest = times.iter().fold(1f32, |a, v| a.max(*v));
    let shown = taps.iter().filter(|t| t.1 > 0.05);
    let last = shown.fold(longest, |a, t| a.max(t.0));
    (taps, last.min(longest * 8.) * 1.08)
}

fn field(m: &Module) -> [f32; 4] {
    let p = &m.params;
    let (gain, balance, width) = match m.kind {
        Kind::Tool => {
            let g = [1, 2].map(|i| amp(p[0]) * if on(p[i]) { -1. } else { 1. });
            let (w, b) = (p[3], p[4]);
            let mid = (1. + w) * 0.5;
            let side = (1. - w) * 0.5;
            let (l, r) = ((1. - b).min(1.), (1. + b).min(1.));
            let mut f = [
                mid * g[0] * l,
                side * g[1] * l,
                side * g[0] * r,
                mid * g[1] * r,
            ];
            if on(p[7]) {
                f = [f[1], f[0], f[3], f[2]];
            }
            return f;
        }
        Kind::Stereo => {
            let (a, b) = (amp(p[1]), amp(p[2]));
            let (own, other) = ((a + b) * 0.5, (a - b) * 0.5);
            let (sin, cos) = (p[5] * std::f32::consts::FRAC_PI_4).sin_cos();
            return [
                own * cos - other * sin,
                other * cos - own * sin,
                other * cos + own * sin,
                own * cos + other * sin,
            ];
        }
        _ => (amp(p[0]), p[1], p[2]),
    };
    let (own, other) = ((1. + width) * 0.5 * gain, (1. - width) * 0.5 * gain);
    let (l, r) = ((1. - balance).min(1.), (1. + balance).min(1.));
    [own * l, other * l, other * r, own * r]
}

/// Two cycles of a test signal, or a stretch of noise.
fn signal(p: &[f32], points: usize) -> (Vec<f32>, f32) {
    let kind = choice(p[1]);
    let mut dice = kit::Dice::new(9);
    let mut low = 0f32;
    let level = (p[0] / 60. + 1.).clamp(0.05, 1.);
    let wave = |t: f32| match kind {
        1 => 1. - 4. * ((t + 0.25).fract() - 0.5).abs(),
        2 => {
            if t.fract() < 0.5 {
                1.
            } else {
                -1.
            }
        }
        3 => 2. * t.fract() - 1.,
        6 => f32::from(t.fract() < 0.02),
        // A sweep, compressed to what fits.
        7 => (std::f32::consts::TAU * (12f32.powf(t / 2.) - 1.) * 0.9).sin(),
        _ => (std::f32::consts::TAU * t).sin(),
    };
    let curve = line(points, 0., 2., |t| t)
        .into_iter()
        .map(|t| {
            level
                * match kind {
                    4 => dice.roll(),
                    5 => {
                        low += (dice.roll() - low) * 0.35;
                        low * 1.8
                    }
                    _ => wave(t),
                }
        })
        .collect();
    let seconds = match kind {
        4 | 5 => 0.01,
        7 => tools::SWEEP as f32,
        _ => 2. / p[2],
    };
    (curve, seconds)
}

/// What can be dragged in a module's picture. `x` is a frequency in a
/// response and an input level in a level curve, `y` the gain or output there.
pub fn handles(m: &Module) -> Vec<Handle> {
    let p = &m.params;
    let handle = |x: f32, y: f32, across, up, wide| Handle {
        x,
        y,
        across,
        up,
        wide,
        on: true,
    };
    match m.kind {
        Kind::EqPlus => (0..eq::ALL)
            .map(|b| {
                let at = eq::place(b, 0);
                let kind = eq::kind(p, b);
                let gains = eq::gains(kind);
                Handle {
                    x: p[at + 1],
                    y: if gains { p[at + 2] } else { 0. },
                    across: Some(at + 1),
                    up: gains.then_some(at + 2),
                    wide: (kind != eq::TILT).then_some(at + 3),
                    on: kind > 0,
                }
            })
            .collect(),
        Kind::Eq => (0..3)
            .map(|b| {
                let at = 1 + b * 3;
                handle(p[at], p[at + 1], Some(at), Some(at + 1), Some(at + 2))
            })
            .collect(),
        Kind::Lowpass | Kind::Bandpass | Kind::Highpass => {
            let up = 20. * p[2].log10();
            let up = if m.kind == Kind::Bandpass { 0. } else { up };
            vec![handle(p[1], up, Some(1), None, Some(2))]
        }
        Kind::DeEsser => vec![handle(p[1], -p[3], Some(1), None, Some(3))],
        Kind::Split if m.routing == Routing::Bands => {
            vec![handle(p[1], 0., Some(1), None, None)]
        }
        Kind::Multiband => (0..2 + choice(p[1]).min(1))
            .map(|i| handle(p[3 + i], 0., Some(3 + i), None, None))
            .collect(),
        Kind::FreqSplit => (1..4)
            .chain(spectral::UPPER..spectral::UPPER + spectral::chains(p) - spectral::PARTS)
            .filter(|i| *i < 4 || choice(p[m.kind.first()]) == 0)
            .map(|i| handle(p[i], 0., Some(i), None, Some(4)))
            .collect(),
        Kind::CompPlus => vec![handle(p[1], p[1] + p[6], Some(1), None, Some(2))],
        Kind::Compressor => vec![handle(p[1], p[1] + p[6], Some(1), None, Some(2))],
        Kind::Expander => vec![handle(p[1], p[1] + p[8], Some(1), None, Some(2))],
        Kind::UpDown => vec![
            handle(p[1], p[1] + p[10], Some(1), None, Some(2)),
            handle(p[3], p[3] + p[10], Some(3), None, Some(4)),
        ],
        Kind::Gate => vec![handle(p[1], p[1], Some(1), None, Some(3))],
        Kind::Isolator => {
            let f = bands::crossings(m.kind, p);
            let mut all: Vec<Handle> = (0..2)
                .map(|i| handle(f[i], 0., Some(6 + i), None, None))
                .collect();
            // The gains in the middle of what they turn.
            let places = [
                (f[0] * 20.).sqrt(),
                (f[0] * f[1]).sqrt(),
                (f[1] * 2e4).sqrt(),
            ];
            all.extend((0..3).map(|b| Handle {
                on: !on(p[3 + b]),
                ..handle(places[b], p[b], None, Some(b), None)
            }));
            all
        }
        Kind::TwoWay => vec![handle(p[0], 0., Some(0), None, None)],
        Kind::Corners => vec![handle(p[1], p[2], Some(1), Some(2), None)],
        Kind::BandSplit => (0..2)
            .map(|i| handle(bands::crossings(m.kind, p)[i], 0., Some(i), None, None))
            .collect(),
        Kind::Tilt => vec![
            handle(p[2], 0., Some(2), None, Some(3)),
            handle(12_000., p[1], None, Some(1), Some(3)),
        ],
        Kind::Emphasis => vec![handle(p[1], p[2], Some(1), Some(2), Some(3))],
        Kind::Ladder => vec![handle(p[1], 0., Some(1), None, Some(2))],
        Kind::FilterPair => (0..2)
            .map(|i| {
                let at = filters::HEAD + i * filters::EACH;
                Handle {
                    on: p[at] > 0. || p[filters::character(i)] > 0.,
                    ..handle(p[at + 1], 0., Some(at + 1), None, Some(at + 2))
                }
            })
            .collect(),
        Kind::Comb if choice(p[1]) == 0 => {
            vec![handle(p[2], 0., Some(2), None, Some(5))]
        }
        Kind::Clipper => {
            let f = clipper::crossings(p);
            let places = [
                (f[0] * 20.).sqrt(),
                (f[0] * f[1]).sqrt(),
                (f[1] * 2e4).sqrt(),
            ];
            let edges = (0..2).map(|i| handle(f[i], 0., Some(2 + i), None, None));
            let tops = (0..3).map(|b| handle(places[b], p[4 + b] + p[10], None, Some(4 + b), None));
            edges.chain(tops).collect()
        }
        Kind::Passive => {
            let [low, peak, high] = passive::chosen(p);
            vec![
                handle(low, p[2], None, Some(2), Some(1)),
                handle(low * 4., p[3], None, Some(3), Some(1)),
                handle(peak, p[5], None, Some(5), Some(6)),
                handle(high.min(19_000.), p[8], None, Some(8), Some(7)),
            ]
        }
        Kind::Mids => {
            let hz = mids::chosen(p);
            (0..3)
                .map(|i| handle(hz[i], p[2 + i * 2], None, Some(2 + i * 2), Some(1 + i * 2)))
                .collect()
        }
        // Both curves, one after the other.
        Kind::Contour => (0..contour::POINTS * 2)
            .map(|i| {
                let hz = contour::place(i % contour::POINTS);
                let at = contour::HEAD + i;
                handle(hz, p[at], None, Some(at), None)
            })
            .collect(),
        _ => vec![],
    }
}
/// Parameters that make no difference as the others stand.
pub fn idle(m: &Module, n: usize) -> bool {
    let p = &m.params;
    if let Some([sync, beats, phase]) = fx::pace::places(m.kind) {
        let synced = on(p[sync]);
        // A sweep that stands still has no use for a speed.
        let still = m.kind != Kind::Tremolo && choice(p[m.kind.first() + 1]) == fx::swirl::HELD;
        if n == 1 && synced || (n == beats || n == phase) && !synced {
            return true;
        }
        if still && [1, sync, beats, phase].contains(&n) {
            return true;
        }
        return m.kind != Kind::Tremolo && idle_sweep(m, n);
    }
    if m.rests_in_time(n) || m.rests_lined(n) {
        return true;
    }
    if n >= m.kind.first() {
        return idle_later(m, n);
    }
    let either = |sync: usize, free: usize, beats: usize| {
        n == free && on(p[sync]) || n == beats && !on(p[sync])
    };
    match m.kind {
        Kind::DelayPlus | Kind::PingPong => either(2, 1, 3),
        Kind::DualDelay => either(1, 2, 3) || either(1, 5, 6),
        // A space takes the place of the impulse.
        Kind::Convolver => n == 1 && p[impulse::SPACE] != 0.,
        Kind::FourTap => (0..4).any(|t| either(1, 3 + t * 4, 4 + t * 4)),
        Kind::Echo => either(2, 1, 3),
        Kind::EqPlus => eq_idle(p, n),
        Kind::Multiband => n == 5 && choice(p[1]) == 0 || n >= 27 && choice(p[1]) == 0,
        Kind::CompPlus => {
            n == 11 && choice(p[10]) == 0 || n == 2 && choice(p[dynamics::RATIO_BY]) == 1
        }
        Kind::UpDown => n == 12 && choice(p[11]) == 0,
        Kind::Expander => n == 10 && choice(p[9]) == 0,
        Kind::Resonator => n >= 8 && n.is_multiple_of(2) && choice(p[2]) == 2,
        Kind::Split => n == 1 && m.routing != Routing::Bands,
        Kind::Isolator => n == 8 && choice(p[9]) == 1 || n < 3 && on(p[3 + n]),
        Kind::BandSplit => n == 2 && choice(p[3]) == 1,
        Kind::TwoWay => n == 1 && choice(p[2]) == 1,
        Kind::Offset => n == 1 && on(p[2]),
        Kind::VoltClock => volts::clock::idle(p, n),
        Kind::VoltSynth => volts::synth::idle(p, n),
        Kind::MidiControl => midi_out::control::idle(p, n),
        Kind::MidiProgram => midi_out::program::idle(p, n),
        Kind::Passive => n == 6 && p[5] == 0.,
        Kind::Nudge => (1..4).contains(&n) && n != choice(p[0]) + 1,
        Kind::Comb => n == 2 && choice(p[1]) != 0 || n == 3 && choice(p[1]) == 0,
        Kind::Ladder => {
            let at = specs_from_end(m, 3);
            either(at, at - 1, at + 1)
        }
        Kind::FilterPair => {
            let at = specs_from_end(m, 3);
            let own = n.wrapping_sub(filters::HEAD);
            // The drive bends the sound of a filter that is off as well.
            let off = own < filters::EACH * 2 && ![0, 3].contains(&(own % filters::EACH));
            either(at, at - 1, at + 1)
                || off
                    && choice(p[filters::HEAD + own / filters::EACH * filters::EACH]) == 0
                    && choice(p[filters::character(own / filters::EACH)]) == 0
        }
        _ => false,
    }
}
/// The same for the bands of the equalizer.
fn eq_idle(p: &[f32], n: usize) -> bool {
    let Some((band, field)) = eq::band_of(n) else {
        return false;
    };
    let kind = eq::kind(p, band);
    match field {
        0 => kind >= eq::TILT,
        2 => !eq::gains(kind),
        3 => kind == 0 || kind == eq::TILT,
        4 => !matches!(kind, 4 | 5 | eq::TURN),
        eq::EACH => false,
        _ => kind == 0,
    }
}
/// The same for the chorus, the flanger and the phaser.
fn idle_sweep(m: &Module, n: usize) -> bool {
    let p = &m.params;
    let [character, sweep, position] = fx::swirl::places(m.kind);
    let (own, sweep) = (choice(p[character]) > 0, choice(p[sweep]));
    let endless = fx::swirl::endless(sweep);
    match (m.kind, n) {
        _ if n == position => sweep != fx::swirl::HELD,
        (Kind::Phaser, 5) => endless,
        // How many stages or voices there are is up to the character.
        (Kind::Phaser, 6) => own || sweep == fx::swirl::VOWEL,
        (Kind::Chorus, 4) => own || endless,
        (Kind::Flanger, 2) => endless,
        _ => false,
    }
}
/// The same for settings that a device got after its first build.
fn idle_later(m: &Module, n: usize) -> bool {
    let p = &m.params;
    match m.kind {
        Kind::EqPlus => eq_idle(p, n),
        Kind::CompPlus => match n {
            dynamics::SLOPE => choice(p[dynamics::RATIO_BY]) == 0,
            dynamics::COLOUR_TYPE => p[dynamics::COLOUR] == 0.,
            n => {
                (dynamics::TIMING..dynamics::RATIO_BY).contains(&n)
                    && p[dynamics::DETECT_BANDS] == 0.
            }
        },
        Kind::LoudSplit => n == spectral::LOW_THRESHOLD && choice(p[n - 1]) == 0,
        Kind::FreqSplit => {
            let own = choice(p[m.kind.first()]) == 0;
            let used = spectral::UPPER + spectral::chains(p) - spectral::PARTS;
            n >= spectral::UPPER && (n >= used || !own)
        }
        Kind::Crusher => match n {
            fx::crush::CYCLE => !fx::crush::follows(p),
            fx::crush::DRIVE => choice(p[fx::crush::SHAPE]) == 0,
            _ => false,
        },
        Kind::FreqShift => match n {
            fx::shift::LOOP => on(p[fx::shift::LOOP_SYNC]) || p[3] == 0.,
            fx::shift::LOOP_SYNC => p[3] == 0.,
            n if n == fx::shift::LOOP_SYNC + 1 => !on(p[n - 1]) || p[3] == 0.,
            n => n == fx::shift::SYNC + 1 && !on(p[n - 1]),
        },
        Kind::Saturator => n > colour::LEVELS && choice(p[colour::LEVELS]) == 0,
        Kind::Ladder | Kind::FilterPair => {
            let shaper = m.kind.first();
            let bends = shaper + 1..shaper + 3;
            // An edge without its character.
            let edge = (0..2).map(filters::character).any(|c| n == c + 1 && p[c] == 0.);
            bends.contains(&n) && choice(p[shaper]) == 0 || m.kind == Kind::FilterPair && edge
        }
        Kind::Convolver => n == impulse::BEND && p[impulse::FADE] == 0.,
        Kind::DelayPlus | Kind::DualDelay | Kind::PingPong | Kind::FourTap => {
            // A blur takes the place of the character, and a tap without a
            // filter has no use for a cutoff.
            let four = m.kind == Kind::FourTap;
            n == echoes::character(m.kind) && p[echoes::blur(m.kind)] != 0.
                || four && (0..4).any(|t| n == echoes::tap(t)[1] && p[n - 1] == 0.)
        }
        _ => false,
    }
}
/// The parameter so many places before the last of the first ones.
fn specs_from_end(m: &Module, back: usize) -> usize {
    m.kind.first() - 1 - back
}
/// The few settings that say most about a module as it is set.
pub fn telling(m: &Module, count: usize) -> Vec<usize> {
    let specs = m.kind.specs();
    let mut all: Vec<usize> = match m.kind {
        // The gains of the bands in use.
        Kind::EqPlus => (0..eq::ALL)
            .map(|b| eq::place(b, 0))
            .filter(|&at| m.params[at] > 0.)
            .map(|at| {
                let gains = (1. ..=3.).contains(&m.params[at]);
                at + if gains { 2 } else { 1 }
            })
            .filter(|&n| specs[n].unit != Unit::Db || m.params[n] != 0.)
            .collect(),
        Kind::Multiband => vec![9, 15, 21],
        Kind::Clipper => vec![4, 5, 6],
        Kind::Passive => vec![2, 3, 5],
        Kind::Mids => vec![2, 4, 6],
        Kind::VoltClock => vec![if choice(m.params[0]) == 0 { 1 } else { 2 }, 3, 8],
        Kind::VoltSynth => vec![3, 4, 17],
        Kind::VoltOut => vec![0, 1, 4],
        Kind::MidiControl => midi_out::control::telling(&m.params),
        Kind::FilterPair => vec![
            filters::HEAD,
            filters::HEAD + 1,
            filters::HEAD + filters::EACH + 1,
        ],
        _ => vec![],
    };
    if all.is_empty() {
        all = (0..specs.len())
            .filter(|&n| specs[n].name != "Mix" && !idle(m, n))
            .collect();
    }
    all.truncate(count);
    all
}
/// Parameters that come in sets, one of which is shown at a time: name of a
/// set, where the first begins, size and how many are in use. An equalizer
/// has its later bands elsewhere: `eq::place` knows where.
pub fn sets(m: &Module) -> Option<(&'static str, usize, usize, usize)> {
    Some(match m.kind {
        Kind::EqPlus => ("Band", eq::HEAD, eq::EACH, eq::ALL),
        Kind::Multiband => {
            let count = 3 + choice(m.params[1]).min(1);
            ("Band", dynamics::FIRST, dynamics::STEP, count)
        }
        Kind::FourTap => ("Tap", 3, 4, 4),
        Kind::MidiControl => {
            let (head, each) = (midi_out::control::HEAD, midi_out::control::EACH);
            ("Knob", head, each, midi_out::control::SLOTS)
        }
        Kind::Resonator => ("Voice", 8, 2, echoes::VOICES),
        Kind::FilterPair => ("Filter", filters::HEAD, filters::EACH, 2),
        Kind::Contour => {
            let count = contour::POINTS * 2 / contour::EACH;
            ("Points", contour::HEAD, contour::EACH, count)
        }
        _ => return None,
    })
}
/// One line about a device for the screen.
pub fn about(m: &Module, rate: Rate) -> String {
    let late = m.latency_at(rate);
    let name = catalog::title(m.kind);
    if late > 0 {
        format!(
            "{name}, {:.1} ms latency, compensated",
            late as f32 / rate.f32() * 1000.
        )
    } else {
        name.into()
    }
}
