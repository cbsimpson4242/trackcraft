// SPDX-License-Identifier: GPL-3.0-or-later
//! From messages to positions: controllers of fourteen bits and NRPN put
//! together, knobs without end counted, and parameters kept from leaping.
use crate::session::{
    control::{Mapping, Reading, Signal, Takeover},
    LiveMidi,
};
use std::time::{Duration, Instant};

/// How far a control has moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// 0 to 1, and the plain seven bits where that is all there is.
    At(f32, Option<u8>),
    /// Steps of an NRPN's own increments.
    By(i32),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub channel: u8,
    pub signal: Signal,
    pub value: Value,
}

/// State of one channel of one port.
#[derive(Clone, Copy)]
struct Channel {
    /// First halves of pairs, or 255.
    high: [u8; 32],
    /// The selected parameter. 127 twice for none, and whether it is a
    /// registered one.
    parameter: (u8, u8),
    registered: bool,
    data: u8,
}
/// Puts the messages of one port together.
#[derive(Clone)]
pub struct Assembler(Box<[Channel; 16]>);
impl Default for Assembler {
    fn default() -> Self {
        let channel = Channel {
            high: [255; 32],
            parameter: (127, 127),
            registered: false,
            data: 0,
        };
        Self(Box::new([channel; 16]))
    }
}
impl Assembler {
    /// What a message moves. One can be read in two ways: as a controller of
    /// its own, and as half of a pair.
    pub fn feed(&mut self, message: LiveMidi, mut sink: impl FnMut(Move)) {
        let channel = message.channel() & 15;
        let c = &mut self.0[channel as usize];
        let mut say = |signal, value| {
            sink(Move {
                channel,
                signal,
                value,
            })
        };
        let seven = |v: u8| Value::At(v.min(127) as f32 / 127., Some(v.min(127)));
        let fourteen = |high: u8, low: u8| {
            let v = (high as u16 & 127) << 7 | low as u16 & 127;
            Value::At(v as f32 / 16383., None)
        };
        match message {
            LiveMidi::Bend { value, .. } => {
                let v = (value as i32 + 8192).clamp(0, 16383);
                say(Signal::Bend, Value::At(v as f32 / 16383., None));
            }
            LiveMidi::Pressure {
                key: None, value, ..
            } => say(Signal::Pressure, seven(value)),
            LiveMidi::On { key, velocity, .. } => say(Signal::Note(key), seven(velocity)),
            LiveMidi::Lift { .. } => {}
            LiveMidi::Off { key, .. } => say(Signal::Note(key), seven(0)),
            LiveMidi::Control { control, value, .. } => {
                let number = (c.parameter.0 as u16) << 7 | c.parameter.1 as u16;
                let selected = !c.registered && c.parameter != (127, 127);
                match control {
                    98..=101 => {
                        let half = if control % 2 == 1 {
                            &mut c.parameter.0
                        } else {
                            &mut c.parameter.1
                        };
                        *half = value;
                        c.registered = control >= 100;
                        return;
                    }
                    6 if selected => {
                        c.data = value;
                        return say(Signal::Nrpn(number), fourteen(value, 0));
                    }
                    38 if selected => {
                        return say(Signal::Nrpn(number), fourteen(c.data, value));
                    }
                    96 if selected => return say(Signal::Nrpn(number), Value::By(1)),
                    97 if selected => return say(Signal::Nrpn(number), Value::By(-1)),
                    _ => {}
                }
                say(Signal::Cc(control), seven(value));
                match control {
                    0..=31 => {
                        c.high[control as usize] = value;
                        // Some devices leave the second half out where it is
                        // zero, or send it later.
                        say(Signal::Fine(control), fourteen(value, 0));
                    }
                    32..=63 => {
                        let high = c.high[control as usize - 32];
                        if high < 128 {
                            say(Signal::Fine(control - 32), fourteen(high, value));
                        }
                    }
                    _ => {}
                }
            }
            LiveMidi::Pressure { .. } | LiveMidi::Express { .. } => {}
        }
    }
}

/// Where a control was last, for as long as the program runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grip {
    last: Option<f32>,
    /// The value the control last gave. The control holds the parameter while
    /// that is still what it has.
    given: Option<f32>,
    /// A button that is down.
    down: bool,
}
/// Closer than this, a control and its parameter are together. A control of
/// seven bits moves by a little less than 0.008.
const NEAR: f32 = 0.012;
/// How far a step of a knob without end turns a continuous parameter.
const STEP: f32 = 1. / 128.;

impl Grip {
    /// The next value of a parameter with so many steps, zero for a smooth
    /// one, that is at `now`. None if the control does not move it.
    pub fn turn(&mut self, m: &Mapping, value: Value, now: f32, steps: u32) -> Option<f32> {
        let raw = match value {
            Value::By(n) => return Some(self.step(m, n, now, steps)),
            Value::At(x, raw) => (x, raw),
        };
        if let Some(n) = raw.1.and_then(|v| m.reading.steps(v)) {
            // Some send a zero in between.
            return (n != 0).then(|| self.step(m, n, now, steps));
        }
        let x = raw.0;
        match m.reading {
            Reading::Toggle => {
                let pressed = x > 0. && !self.down;
                self.down = x > 0.;
                let on = m.position(now) >= 0.5;
                pressed.then(|| m.value(if on { 0. } else { 1. }))
            }
            Reading::Hold => {
                let down = x > 0.;
                (std::mem::replace(&mut self.down, down) != down)
                    .then(|| m.value(if down { 1. } else { 0. }))
            }
            _ => self.follow(m, x, now),
        }
    }
    fn step(&mut self, m: &Mapping, n: i32, now: f32, steps: u32) -> f32 {
        let one = if steps > 0 { 1. / steps as f32 } else { STEP };
        let sign = if m.invert { -1. } else { 1. };
        let sign = if m.high < m.low { -sign } else { sign };
        let (low, high) = (m.low.min(m.high), m.low.max(m.high));
        (now + n as f32 * one * sign).clamp(low, high)
    }
    fn follow(&mut self, m: &Mapping, x: f32, now: f32) -> Option<f32> {
        let last = self.last.replace(x);
        let here = m.position(now);
        // Whoever else has moved the parameter has taken it away.
        let held = self.given.is_some_and(|g| (g - now).abs() < 1e-3);
        let to = match m.takeover {
            Takeover::Jump => x,
            _ if held || (x - here).abs() < NEAR => x,
            Takeover::Pickup => {
                let passed = last.is_some_and(|last| (last - here) * (x - here) <= 0.);
                if !passed {
                    self.given = None;
                    return None;
                }
                x
            }
            Takeover::Scale => {
                let last = last?;
                // Whatever is left of the way is shared out evenly.
                let scaled = if x > last {
                    here + (x - last) * (1. - here) / (1. - last).max(1e-6)
                } else if x < last {
                    here - (last - x) * here / last.max(1e-6)
                } else {
                    return None;
                };
                self.given = None;
                let v = m.value(scaled.clamp(0., 1.));
                if (scaled - x).abs() < 1e-4 {
                    self.given = Some(v);
                }
                return Some(v);
            }
        };
        let v = m.value(to);
        self.given = Some(v);
        Some(v)
    }
}

/// Finds out what kind of control is being turned while it is learned.
#[derive(Clone, Debug, Default)]
pub struct Probe {
    first: Option<(Move, Instant)>,
    values: Vec<u8>,
}
impl Probe {
    /// How long a control that has just been learned is watched.
    pub const LAST: Duration = Duration::from_secs(3);
    /// The best guess after another message, or None for one that belongs to
    /// something else.
    pub fn watch(&mut self, m: Move, at: Instant) -> Option<(Move, Reading)> {
        let Some((first, _)) = self.first else {
            // The second half of a pair or a pedal is not what was turned.
            let whole = !matches!(m.signal, Signal::Fine(_))
                && !matches!(m.signal, Signal::Cc(32..=63) if self.values.is_empty())
                && !matches!(m.signal, Signal::Cc(64));
            // Nobody learns a control by letting go of it.
            let on = !matches!((m.signal, m.value), (Signal::Note(_), Value::At(x, _)) if x == 0.);
            if !whole || !on {
                return None;
            }
            self.first = Some((m, at));
            self.values.extend(raw(m));
            return Some((m, self.reading(m.signal)));
        };
        // A pair says so by its second half.
        if let (Signal::Cc(n), Signal::Cc(low)) = (first.signal, m.signal) {
            if n < 32 && low == n + 32 && m.channel == first.channel {
                let fine = Move {
                    signal: Signal::Fine(n),
                    ..first
                };
                self.first = Some((fine, at));
                return Some((fine, Reading::Absolute));
            }
        }
        if (m.channel, m.signal) != (first.channel, first.signal) {
            return None;
        }
        if self.values.len() < 32 {
            self.values.extend(raw(m));
        }
        Some((first, self.reading(first.signal)))
    }
    fn reading(&self, signal: Signal) -> Reading {
        if matches!(signal, Signal::Note(_)) {
            return Reading::Toggle;
        }
        let v = &self.values;
        let all = |f: fn(&u8) -> bool| v.len() >= 3 && v.iter().all(f);
        let some = |x: u8| v.contains(&x);
        if !matches!(signal, Signal::Cc(_)) || v.len() < 3 {
            return Reading::Absolute;
        }
        if v.iter().all(|x| matches!(x, 0 | 127)) && some(0) {
            return Reading::Toggle;
        }
        // A knob that stands somewhere never sends the same place twice.
        let repeats = v.windows(2).any(|w| w[0] == w[1]);
        let turns = v.windows(2).any(|w| w[0].abs_diff(w[1]) > 40);
        if !repeats && !turns {
            return Reading::Absolute;
        }
        if all(|x| matches!(x, 1..=8 | 65..=72)) && (some(1) || some(2)) {
            let back = v.iter().any(|x| *x >= 65);
            return if back { Reading::Signed } else { Reading::Twos };
        }
        if all(|x| matches!(x, 1..=8 | 120..=127)) {
            return Reading::Twos;
        }
        if all(|x| (56..=72).contains(x)) && repeats {
            return Reading::Offset;
        }
        Reading::Absolute
    }
    pub fn over(&self, now: Instant) -> bool {
        self.first
            .is_some_and(|f| now.saturating_duration_since(f.1) > Self::LAST)
    }
}
fn raw(m: Move) -> Option<u8> {
    match m.value {
        Value::At(_, raw) => raw,
        Value::By(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::control::{Goal, Source};

    fn cc(control: u8, value: u8) -> LiveMidi {
        LiveMidi::Control {
            channel: 3,
            control,
            value,
        }
    }
    fn feed(a: &mut Assembler, m: LiveMidi) -> Vec<(Signal, f32)> {
        let mut out = vec![];
        a.feed(m, |m| match m.value {
            Value::At(x, _) => out.push((m.signal, x)),
            Value::By(n) => out.push((m.signal, n as f32)),
        });
        out
    }

    #[test]
    fn every_kind_of_message_is_read() {
        let mut a = Assembler::default();
        let bend = |value| LiveMidi::Bend { channel: 0, value };
        assert_eq!(feed(&mut a, bend(-8192)), [(Signal::Bend, 0.)]);
        assert_eq!(feed(&mut a, bend(8191)), [(Signal::Bend, 1.)]);
        let press = LiveMidi::Pressure {
            channel: 0,
            key: None,
            value: 127,
        };
        assert_eq!(feed(&mut a, press), [(Signal::Pressure, 1.)]);
        let on = LiveMidi::On {
            channel: 0,
            key: 40,
            velocity: 127,
        };
        assert_eq!(feed(&mut a, on), [(Signal::Note(40), 1.)]);
        let off = LiveMidi::Off {
            channel: 0,
            key: 40,
        };
        assert_eq!(feed(&mut a, off), [(Signal::Note(40), 0.)]);
        assert_eq!(feed(&mut a, cc(70, 127)), [(Signal::Cc(70), 1.)]);
    }

    #[test]
    fn halves_become_fourteen_bits() {
        let mut a = Assembler::default();
        // The second half alone means nothing.
        assert_eq!(feed(&mut a, cc(33, 5)), [(Signal::Cc(33), 5. / 127.)]);
        let got = feed(&mut a, cc(1, 64));
        assert_eq!(got[1], (Signal::Fine(1), 8192. / 16383.));
        let got = feed(&mut a, cc(33, 5));
        assert_eq!(got[1], (Signal::Fine(1), 8197. / 16383.));
        // Another channel has halves of its own.
        let other = LiveMidi::Control {
            channel: 4,
            control: 33,
            value: 1,
        };
        assert_eq!(feed(&mut a, other).len(), 1);
    }

    #[test]
    fn nrpn_takes_its_number_first_and_then_data() {
        let mut a = Assembler::default();
        let n = Signal::Nrpn(2 * 128 + 5);
        assert!(feed(&mut a, cc(99, 2)).is_empty() && feed(&mut a, cc(98, 5)).is_empty());
        assert_eq!(feed(&mut a, cc(6, 127)), [(n, 16256. / 16383.)]);
        assert_eq!(feed(&mut a, cc(38, 127)), [(n, 1.)]);
        assert_eq!(feed(&mut a, cc(96, 0)), [(n, 1.)]);
        assert_eq!(feed(&mut a, cc(97, 0)), [(n, -1.)]);
        // A registered parameter is not one of these, nor is no parameter.
        feed(&mut a, cc(101, 0));
        feed(&mut a, cc(100, 0));
        assert_eq!(feed(&mut a, cc(6, 2))[0].0, Signal::Cc(6));
        feed(&mut a, cc(99, 127));
        feed(&mut a, cc(98, 127));
        assert_eq!(feed(&mut a, cc(6, 2))[0].0, Signal::Cc(6));
    }

    fn mapping(takeover: Takeover, reading: Reading) -> Mapping {
        let from = Source {
            port: String::new(),
            channel: None,
            signal: Signal::Cc(1),
        };
        let mut m = Mapping::new(from, Goal::Master);
        (m.takeover, m.reading) = (takeover, reading);
        m
    }
    /// Drive a parameter from `now` with seven-bit values.
    fn drive(m: &Mapping, mut now: f32, values: &[u8]) -> Vec<f32> {
        let mut g = Grip::default();
        let mut out = vec![];
        for &v in values {
            let value = Value::At(v as f32 / 127., Some(v));
            if let Some(x) = g.turn(m, value, now, 0) {
                now = x;
            }
            out.push((now * 127.).round());
        }
        out
    }

    #[test]
    fn a_control_takes_over_in_the_way_it_should() {
        let at = |x: f32| x / 127.;
        let jump = mapping(Takeover::Jump, Reading::Absolute);
        assert_eq!(drive(&jump, at(100.), &[10, 20]), [10., 20.]);
        // Nothing until it passes the value, from either side, or meets it.
        let pick = mapping(Takeover::Pickup, Reading::Absolute);
        let got = drive(&pick, at(100.), &[10, 60, 110, 90, 5]);
        assert_eq!(got, [100., 100., 110., 90., 5.]);
        let got = drive(&pick, at(20.), &[90, 30, 21, 40]);
        assert_eq!(got, [20., 20., 21., 40.]);
        // Both arrive at the ends together, and stay together from there.
        let scale = mapping(Takeover::Scale, Reading::Absolute);
        let got = drive(&scale, at(100.), &[27, 77, 127, 60]);
        assert_eq!(got, [100., 114., 127., 60.]);
        let got = drive(&scale, at(100.), &[50, 25, 0, 9]);
        assert_eq!(got, [100., 50., 0., 9.]);
    }

    #[test]
    fn a_parameter_that_was_moved_elsewhere_has_to_be_picked_up_again() {
        let m = mapping(Takeover::Pickup, Reading::Absolute);
        let mut g = Grip::default();
        let at = |x: u8| Value::At(x as f32 / 127., Some(x));
        assert_eq!(g.turn(&m, at(64), 64. / 127., 0), Some(64. / 127.));
        // Large steps of a control that has it are fine.
        assert_eq!(g.turn(&m, at(90), 64. / 127., 0), Some(90. / 127.));
        // The mouse has moved it since.
        assert_eq!(g.turn(&m, at(91), 0.1, 0), None);
        assert_eq!(g.turn(&m, at(50), 0.1, 0), None);
        assert_eq!(g.turn(&m, at(5), 0.1, 0), Some(5. / 127.));
    }

    #[test]
    fn knobs_without_end_step_and_buttons_change_sides() {
        for (reading, up, down) in [
            (Reading::Twos, 2, 126),
            (Reading::Offset, 66, 62),
            (Reading::Signed, 2, 66),
        ] {
            let mut m = mapping(Takeover::Pickup, reading);
            let from = 64. / 127.;
            assert_eq!(drive(&m, from, &[up, up, down]), [66., 68., 66.]);
            m.invert = true;
            assert_eq!(drive(&m, from, &[up]), [62.]);
            // One step of a switch is a whole one, and the range holds.
            let mut g = Grip::default();
            m.invert = false;
            let one = Value::At(0., Some(up));
            assert_eq!(g.turn(&m, one, 0.2, 5), Some(0.6));
            m.high = 0.5;
            assert_eq!(g.turn(&m, one, 0.2, 5), Some(0.5));
        }
        let toggle = mapping(Takeover::Jump, Reading::Toggle);
        assert_eq!(
            drive(&toggle, 0., &[127, 0, 90, 90, 0]),
            [127., 127., 0., 0., 0.]
        );
        let mut hold = mapping(Takeover::Jump, Reading::Hold);
        (hold.low, hold.high) = (0.25, 0.75);
        assert_eq!(drive(&hold, 0., &[1, 0]), [95., 32.]);
    }

    #[test]
    fn learning_finds_out_what_kind_of_control_it_is() {
        let guess = |messages: &[LiveMidi]| {
            let (mut a, mut p) = (Assembler::default(), Probe::default());
            let mut out = None;
            for m in messages {
                a.feed(*m, |m| out = p.watch(m, Instant::now()).or(out));
            }
            out.map(|(m, r)| (m.signal, r))
        };
        let row = |values: &[u8]| -> Vec<_> { values.iter().map(|v| cc(20, *v)).collect() };
        let c = Signal::Cc(20);
        assert_eq!(guess(&row(&[60, 61, 63, 66])), Some((c, Reading::Absolute)));
        assert_eq!(guess(&row(&[1, 1, 1])), Some((c, Reading::Twos)));
        assert_eq!(guess(&row(&[127, 127, 126])), Some((c, Reading::Twos)));
        assert_eq!(guess(&row(&[65, 65, 66])), Some((c, Reading::Offset)));
        assert_eq!(guess(&row(&[63, 63, 65])), Some((c, Reading::Offset)));
        assert_eq!(guess(&row(&[1, 1, 65])), Some((c, Reading::Signed)));
        assert_eq!(guess(&row(&[127, 0, 127])), Some((c, Reading::Toggle)));
        // Turned right down, it is still a knob that stands somewhere.
        assert_eq!(guess(&row(&[4, 3, 2, 1, 0])), Some((c, Reading::Absolute)));
        let pair = [cc(7, 60), cc(39, 12), cc(7, 60), cc(39, 90)];
        assert_eq!(guess(&pair), Some((Signal::Fine(7), Reading::Absolute)));
        let nrpn = [cc(99, 1), cc(98, 2), cc(6, 9), cc(38, 0)];
        assert_eq!(guess(&nrpn), Some((Signal::Nrpn(130), Reading::Absolute)));
        assert_eq!(guess(&[cc(64, 127)]), None, "pedals belong to the notes");
        let on = LiveMidi::On {
            channel: 1,
            key: 40,
            velocity: 9,
        };
        assert_eq!(guess(&[on]), Some((Signal::Note(40), Reading::Toggle)));
    }
}
