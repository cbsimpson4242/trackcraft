// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    kernel::{Moment, State, Struck},
    *,
};
use crate::session::RATE;

/// 120 beats a minute.
const TEMPO: f64 = 2. / RATE as f64;

fn unit(kind: Kind, set: &[(&str, f32)]) -> Modulator {
    Modulator::new(kind, Home::Track).with(set)
}
fn at(frame: u64) -> Moment {
    Moment {
        frame: frame as f64,
        beat: frame as f64 * TEMPO,
        tempo: TEMPO,
        bend: 0.,
    }
}
/// A modulator on its own, moved in steps of any size.
struct Bench {
    m: Modulator,
    s: State,
    frame: u64,
}
impl Bench {
    fn new(m: Modulator) -> Self {
        Self {
            m,
            s: State::default(),
            frame: 0,
        }
    }
    fn go(&mut self, frames: u64) -> [f32; 2] {
        self.frame += frames;
        let now = at(self.frame);
        self.s
            .advance(self.m.kind, &self.m.params, &now, frames as f32, &[]);
        self.s.read(self.m.kind, &self.m.params, &now, 7)
    }
    fn strike(&mut self, key: u8, velocity: u8) {
        let note = Struck {
            touch: [0.; 2],
            lift: None,
            stack: [0; 2],
            slice: [0.; 3],
            key: key as f32,
            velocity: velocity as f32 / 127.,
            seed: key as u32 * 31,
            carry: Default::default(),
        };
        self.s.strike(self.m.kind, &self.m.params, &note, 7);
    }
    fn lift(&mut self, speed: Option<f32>) {
        self.s.lift(self.m.kind, &self.m.params, speed);
    }
}
#[track_caller]
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-4, "{a} is not {b}");
}
/// One value, however the way to it is divided.
#[track_caller]
fn reads(m: &Modulator, frame: u64, note: Option<(u8, u8)>, want: f32) {
    for step in [frame.max(1), 16, 7, 256] {
        let mut b = Bench::new(m.clone());
        b.go(0);
        if let Some((key, velocity)) = note {
            b.strike(key, velocity);
        }
        let mut left = frame;
        while left > 0 {
            let n = step.min(left);
            b.go(n);
            left -= n;
        }
        near(b.go(0)[0], want);
    }
}

#[test]
fn an_lfo_draws_every_shape_at_its_rate() {
    let quarter = RATE as u64 / 4 / 2;
    let lfo = |shape: f32| unit(Kind::Lfo, &[("Shape", shape), ("Rate", 2.)]);
    for (shape, want) in [
        (0., [0., 1., 0., -1., 0.]),
        (1., [0., 1., 0., -1., 0.]),
        (2., [-1., -0.5, 0., 0.5, -1.]),
        (3., [1., 0.5, 0., -0.5, 1.]),
        (4., [1., 1., -1., -1., 1.]),
    ] {
        for (i, want) in want.into_iter().enumerate() {
            reads(&lfo(shape), quarter * i as u64, None, want);
        }
    }
    // An eighth of a cycle further a sine is at the root of a half.
    reads(&lfo(0.), quarter / 2, None, 0.5f32.sqrt());
    // Width moves the edge of the square, phase the whole cycle.
    let thin = unit(Kind::Lfo, &[("Shape", 4.), ("Rate", 2.), ("Width", 0.25)]);
    reads(&thin, quarter - 1, None, 1.);
    reads(&thin, quarter + 1, None, -1.);
    let later = unit(Kind::Lfo, &[("Phase", 0.25)]);
    reads(&later, 0, None, 1.);
    let half = unit(Kind::Lfo, &[("Phase", 0.75), ("Range", 1.)]);
    reads(&half, 0, None, 0.);
    reads(&half, RATE as u64 / 4, None, 0.5);
}
#[test]
fn an_lfo_keeps_to_the_beat_with_dots_and_triplets() {
    let beat = RATE as u64 / 2;
    for (i, &(ticks, name)) in crate::session::notefx::RATES.iter().enumerate() {
        let m = unit(
            Kind::Lfo,
            &[("Shape", 2.), ("Clock", 1.), ("Length", i as f32)],
        );
        let frames = beat as f64 * ticks as f64 / crate::session::PPQ as f64;
        let frame = (frames * 1.75).round() as u64;
        let want = 2. * (frame as f64 / frames).fract() as f32 - 1.;
        reads(&m, frame, None, want);
        assert!(!name.is_empty());
    }
    let dotted = crate::session::notefx::RATES[10];
    assert_eq!((dotted.0, dotted.1), (360, "1/8 D"));
}
#[test]
fn random_shapes_repeat_themselves_and_move_as_they_should() {
    let steps = unit(Kind::Lfo, &[("Shape", 5.), ("Rate", 10.)]);
    let smooth = unit(Kind::Lfo, &[("Shape", 6.), ("Rate", 10.)]);
    let cycle = RATE as u64 / 10;
    let mut seen = vec![];
    for i in 0..40 {
        let mut b = Bench::new(steps.clone());
        let a = b.go(i * cycle + 1)[0];
        let z = b.go(cycle - 2)[0];
        assert_eq!(a, z, "a step stands still");
        let mut c = Bench::new(smooth.clone());
        // The smooth one arrives at each step's value by its end.
        near(c.go((i + 1) * cycle - 1)[0], a);
        assert!((-1. ..=1.).contains(&a));
        seen.push(a);
    }
    seen.sort_by(f32::total_cmp);
    seen.dedup();
    assert!(seen.len() == 40 && seen[0] < -0.8 && seen[39] > 0.8);
}
#[test]
fn an_lfo_starts_over_and_fades_in_with_a_note() {
    let m = unit(
        Kind::Lfo,
        &[
            ("Shape", 2.),
            ("Rate", 1.),
            ("Start", 1.),
            ("Fade in", 1000.),
        ],
    );
    let mut b = Bench::new(m);
    b.go(12_345);
    b.strike(60, 100);
    near(b.go(12_000)[0], (2. * 0.25 - 1.) * 0.25);
    near(b.go(24_000)[0], (2. * 0.75 - 1.) * 0.75);
    near(b.go(24_000)[0], -0.5);
    b.strike(60, 100);
    near(b.go(0)[0], 0.);
}
#[test]
fn a_rate_that_changes_makes_no_jump() {
    let mut b = Bench::new(unit(Kind::Lfo, &[("Rate", 3.)]));
    let mut last = b.go(480_000)[0];
    for i in 0..400 {
        b.m.params[2] = 3. + i as f32 * 0.02;
        let x = b.go(16)[0];
        assert!((x - last).abs() < 0.03, "{last} to {x}");
        last = x;
    }
}

#[test]
fn envelopes_go_through_their_stages_on_time() {
    let ms = |ms: u64| ms * RATE as u64 / 1000;
    let adsr = unit(
        Kind::Adsr,
        &[
            ("Attack", 100.),
            ("Decay", 200.),
            ("Sustain", 0.4),
            ("Release", 100.),
            ("Fall bend", 0.),
        ],
    );
    for (at, want) in [
        (0, 0.),
        (25, 0.25),
        (50, 0.5),
        (100, 1.),
        (200, 0.7),
        (300, 0.4),
        (900, 0.4),
    ] {
        reads(&adsr, ms(at), Some((60, 100)), want);
    }
    let held = |hold: f32| {
        unit(
            Kind::Ahdsr,
            &[
                ("Attack", 100.),
                ("Hold", hold),
                ("Decay", 200.),
                ("Sustain", 0.4),
                ("Fall bend", 0.),
            ],
        )
    };
    reads(&held(50.), ms(149), Some((60, 100)), 1.);
    reads(&held(50.), ms(250), Some((60, 100)), 0.7);
    // Without a note there is nothing.
    reads(&adsr, ms(500), None, 0.);
    // A bend leaves both ends where they are.
    let bent = adsr.clone().with(&[("Fall bend", -0.5)]);
    reads(&bent, ms(300), Some((60, 100)), 0.4);
    let t = 0.5f32;
    let eased = t / (t + (1. - t) * 0.125);
    reads(&bent, ms(200), Some((60, 100)), 1. - 0.6 * eased);
    // The release starts wherever it was let go, and is over in time.
    let mut b = Bench::new(adsr);
    b.strike(60, 100);
    near(b.go(ms(50))[0], 0.5);
    b.lift(None);
    near(b.go(ms(50))[0], 0.25);
    // Struck again on the way down, it rises from there.
    b.strike(62, 100);
    near(b.go(0)[0], 0.25);
    near(b.go(ms(50))[0], 0.625);
    b.lift(None);
    near(b.go(ms(100))[0], 0.);
}
#[test]
fn a_long_envelope_loops_while_its_key_is_held() {
    let ms = |ms: u64| ms * RATE as u64 / 1000;
    let m = unit(
        Kind::Stages,
        &[
            ("Stages", 3.),
            ("Start level", 0.2),
            ("Loop", 1.),
            ("Loop from", 1.),
            ("Loop to", 2.),
            ("Release", 100.),
            ("Release bend", 0.),
            ("1 Time", 100.),
            ("1 Level", 1.),
            ("2 Time", 100.),
            ("2 Level", 0.),
            ("3 Time", 100.),
            ("3 Level", 0.6),
            ("4 Time", 100.),
            ("4 Level", 0.5),
        ],
    );
    for (at, want) in [
        (0, 0.2),
        (50, 0.6),
        (100, 1.),
        (150, 0.5),
        (200, 0.),
        (250, 0.3),
        (300, 0.6),
        // Round again, from where the third stage ended.
        (350, 0.3),
        (400, 0.),
        (450, 0.3),
    ] {
        reads(&m, ms(at), Some((60, 100)), want);
    }
    let mut b = Bench::new(m.clone());
    b.strike(60, 100);
    near(b.go(ms(300))[0], 0.6);
    b.lift(None);
    near(b.go(ms(50))[0], 0.3);
    near(b.go(ms(60))[0], 0.);
    // Played on, it leaves the loop and comes to its last stage.
    let mut b = Bench::new(m.clone().with(&[("Key up", 1.)]));
    b.strike(60, 100);
    b.go(ms(250));
    b.lift(None);
    near(b.go(ms(100))[0], 0.55);
    near(b.go(ms(500))[0], 0.5);
    // Without a loop it stays at its last level.
    reads(&m.with(&[("Loop", 0.)]), ms(5000), Some((60, 100)), 0.5);
}
#[test]
fn steps_follow_the_beat_in_every_direction() {
    let step = RATE as u64 / 8;
    let m = |more: &[(&str, f32)]| {
        unit(
            Kind::Steps,
            &[
                ("Steps", 3.),
                ("Step 1", 0.),
                ("Step 2", 0.25),
                ("Step 3", 0.75),
                ("Step 4", 1.),
            ],
        )
        .with(more)
    };
    let values = |m: &Modulator, n: u64| -> Vec<f32> {
        (0..n)
            .map(|i| Bench::new(m.clone()).go(i * step + step / 2)[0])
            .collect()
    };
    let seen = values(&m(&[]), 6);
    assert_eq!(seen, [-1., -0.5, 0.5, 1., -1., -0.5]);
    let one = m(&[("Range", 1.), ("Direction", 1.)]);
    assert_eq!(values(&one, 5), [1., 0.75, 0.25, 0., 1.]);
    let back = m(&[("Range", 1.), ("Direction", 2.)]);
    assert_eq!(values(&back, 8), [0., 0.25, 0.75, 1., 0.75, 0.25, 0., 0.25]);
    let any = values(&m(&[("Direction", 3.)]), 64);
    assert_eq!(any, values(&m(&[("Direction", 3.)]), 64));
    for v in [-1., -0.5, 0.5, 1.] {
        assert!(any.contains(&v));
    }
    // Half of each step is spent on the way from the one before.
    let glide = m(&[("Glide", 0.5)]);
    reads(&glide, step + step / 4, None, -0.75);
    reads(&glide, step + step / 2, None, -0.5);
    // All 64 of them can be used.
    let all = unit(Kind::Steps, &[("Steps", 63.), ("Step 64", 1.)]);
    reads(&all, step * 63 + 10, None, 1.);
    reads(&all, step * 64 + 10, None, 0.);
    // With each note it begins at its first step, without a way there.
    let mut b = Bench::new(m(&[("Start", 1.), ("Glide", 0.5)]));
    b.go(step * 2 + 100);
    b.strike(60, 90);
    near(b.go(0)[0], -1.);
    near(b.go(step + step / 4)[0], -0.75);
}
#[test]
fn random_holds_smooths_and_draws_for_each_note() {
    let m = unit(Kind::Random, &[("Rate", 8.)]);
    let step = RATE as u64 / 8;
    let level = |m: &Modulator, f: u64| Bench::new(m.clone()).go(f)[0];
    let (a, b) = (level(&m, 1), level(&m, step + 1));
    assert_eq!(a, level(&m, step - 1));
    assert_ne!(a, b);
    let smooth = m.clone().with(&[("Smooth", 1.)]);
    near(level(&smooth, step), a);
    near(level(&smooth, step + step / 2), (a + b) / 2.);
    near(level(&smooth, step * 2 - 1), b);
    // Another seed gives other numbers, and so does another modulator.
    let other = m.clone().with(&[("Seed", 5.)]);
    assert_ne!(level(&other, 1), a);
    let one = m.clone().with(&[("Range", 1.)]);
    near(level(&one, 1), (a + 1.) / 2.);
    let noted = m.with(&[("Start", 1.)]);
    let mut x = Bench::new(noted.clone());
    x.strike(60, 90);
    let first = x.go(30_000)[0];
    x.strike(61, 90);
    let second = x.go(10)[0];
    assert_ne!(first, second);
    assert_eq!(second, x.go(90_000)[0]);
    let mut y = Bench::new(noted);
    y.go(500);
    y.strike(60, 20);
    assert_eq!(y.go(5)[0], first, "the same note draws the same number");
}
#[test]
fn a_follower_has_the_attack_release_and_gain_it_is_given() {
    let m = unit(
        Kind::Follower,
        &[("Attack", 10.), ("Release", 100.), ("Gain", 6.)],
    );
    let mut s = State::default();
    let hear = |s: &mut State, x: f32, frames: usize| {
        s.advance(m.kind, &m.params, &at(0), 0., &vec![x; frames]);
        s.read(m.kind, &m.params, &at(0), 0)[0]
    };
    let gain = 10f32.powf(0.3);
    let up = hear(&mut s, 0.4, 480);
    near(up, 0.4 * (1. - (-1f32).exp()) * gain);
    let full = hear(&mut s, 0.4, 48_000);
    near(full, 0.4 * gain);
    near(hear(&mut s, 0., 4800), 0.4 * (-1f32).exp() * gain);
    near(hear(&mut s, 9., 48_000), 1.);
}
#[test]
fn hands_notes_and_midi_give_what_they_are_given() {
    let read = |m: &Modulator| Bench::new(m.clone()).go(0);
    assert_eq!(read(&unit(Kind::Macro, &[("Value", 0.3)]))[0], 0.3);
    near(
        read(&unit(Kind::Macro, &[("Value", 0.3), ("Range", 0.)]))[0],
        -0.4,
    );
    let pad = unit(Kind::Pad, &[("Across", 0.75), ("Up", 0.1)]);
    let [x, y] = read(&pad);
    near(x, 0.5);
    near(y, -0.8);
    // A button is there at once, or on its way.
    let button = |state: f32| unit(Kind::Button, &[("State", state), ("Rise", 100.)]);
    assert_eq!(read(&button(1.))[0], 1.);
    let mut b = Bench::new(button(0.));
    assert_eq!(b.go(0)[0], 0.);
    b.m.params[0] = 1.;
    near(b.go(1200)[0], 0.25);
    b.m.params[0] = 0.;
    near(b.go(1)[0], 0.);
    // Notes.
    let struck = |m: Modulator, key: u8, velocity: u8| {
        let mut b = Bench::new(m);
        b.strike(key, velocity);
        b.go(100)[0]
    };
    near(struck(unit(Kind::Velocity, &[]), 60, 64), 64. / 127.);
    let bent = 0.5 / (0.5 + 0.5 * 0.125);
    let curved = unit(Kind::Velocity, &[("Curve", -0.5)]);
    assert!((struck(curved, 60, 64) - bent).abs() < 5e-3);
    let key = unit(Kind::Key, &[("Centre", 48.), ("Span", 24.)]);
    near(struck(key.clone(), 60, 9), 0.5);
    near(struck(key.clone(), 36, 9), -0.5);
    near(struck(key, 127, 9), 1.);
    let mut lift = Bench::new(unit(Kind::Lift, &[("Where unknown", 0.7)]));
    lift.strike(60, 90);
    near(lift.go(9)[0], 0.7);
    lift.lift(Some(0.2));
    near(lift.go(9)[0], 0.2);
    let mut gate = Bench::new(unit(Kind::Gate, &[("Rise", 10.), ("Fall", 20.)]));
    gate.strike(60, 1);
    near(gate.go(240)[0], 0.5);
    near(gate.go(480)[0], 1.);
    gate.lift(None);
    near(gate.go(480)[0], 0.5);
    near(gate.go(4800)[0], 0.);
    // A finger that presses harder and slides, at once with the first note.
    let mut b = Bench::new(unit(Kind::Pressure, &[("Smooth", 10.)]));
    b.s.feel([0.4, -0.5]);
    near(b.go(0)[0], 0.4);
    b.s.feel([1.4, -0.5]);
    near(b.go(480)[0], 1. - 0.6 * (-1f32).exp());
    let mut b = Bench::new(unit(Kind::Timbre, &[]));
    b.s.feel([0.4, -0.5]);
    near(b.go(0)[0], -0.5);
    b.strike(60, 90);
    near(b.go(48_000)[0], 0.);
    // MIDI starts where it stands, and glides from there.
    let mut wheel = Bench::new(unit(
        Kind::Midi,
        &[("Source", 1.), ("Value", 0.5), ("Smooth", 10.)],
    ));
    near(wheel.go(0)[0], 0.);
    wheel.m.params[3] = 1.;
    near(wheel.go(480)[0], 1. - (-1f32).exp());
    let mut cc = Bench::new(unit(Kind::Midi, &[("Value", 0.25)]));
    near(cc.go(0)[0], 0.25);
}
#[test]
fn maths_make_one_of_two() {
    let sum = |op: f32, more: &[(&str, f32)], a: f32, b: f32| {
        let m = unit(Kind::Maths, &[("Operation", op)]).with(more);
        State::default().combine(&m.params, [a, b], 0.)
    };
    near(sum(0., &[], 0.5, -0.2), 0.3);
    near(sum(1., &[], 0.5, -0.2), -0.1);
    near(sum(2., &[], 0.5, -0.2), -0.2);
    near(sum(3., &[], 0.5, -0.2), 0.5);
    near(sum(4., &[("Blend", 0.25)], 1., 0.), 0.75);
    near(sum(5., &[("Steps", 3.)], 0.6, 0.), 0.5);
    near(sum(5., &[("Steps", 3.)], -0.7, 0.), -0.75);
    let m = unit(Kind::Maths, &[("Operation", 6.), ("Time", 10.)]);
    let mut s = State::default();
    near(s.combine(&m.params, [0.2, 0.], 0.), 0.2);
    let end = 1. - 0.8 * (-1f32).exp();
    let mut t = s;
    near(s.combine(&m.params, [1., 0.], 480.), end);
    for _ in 0..30 {
        t.combine(&m.params, [1., 0.], 16.);
    }
    near(t.combine(&m.params, [1., 0.], 0.), end);
}

fn knob(m: u16, kind: Kind, param: u8) -> Param {
    Param::Modulator {
        modulator: m,
        kind,
        param,
    }
}
#[test]
fn loops_are_refused_in_plain_words() -> Result<()> {
    let mut all = Modulators::default();
    let a = all.add(Modulator::new(Kind::Lfo, Home::Track))?;
    let b = all.add(Modulator::new(Kind::Lfo, Home::Track))?;
    let c = all.add(Modulator::new(Kind::Maths, Home::Track))?;
    let mut link = |from, to| all.connect(from, 0, to, 0.5, "x".into());
    let one = link(a, knob(b, Kind::Lfo, 2))?;
    let error = link(b, knob(a, Kind::Lfo, 2)).unwrap_err().to_string();
    assert!(error.contains("loop"), "{error}");
    assert!(link(a, knob(a, Kind::Lfo, 2)).is_err());
    let amount = Param::Route {
        modulator: a,
        route: one,
    };
    // What `b` gives depends on how far `a` moves it.
    assert!(link(b, amount.clone()).is_err());
    let steer = link(c, amount.clone())?;
    // It does not depend on its own route, and may move that.
    let own = Param::Route {
        modulator: c,
        route: steer,
    };
    link(c, own)?;
    let input = |modulator| {
        Some(Input {
            modulator,
            output: 0,
        })
    };
    assert!(all.wire(c, 0, input(b)).is_err());
    all.wire(c, 0, input(a))?;
    assert!(all.valid());
    // Nothing of what was refused is left.
    assert_eq!(all.get(b).unwrap().routes.len(), 0);
    let order = all.order().unwrap();
    let place = |p: Part| order.iter().position(|x| *x == p).unwrap();
    assert!(place(Part::Unit(0)) < place(Part::Unit(2)));
    assert!(place(Part::Unit(2)) < place(Part::Wire(2, 0)));
    assert!(place(Part::Wire(2, 0)) < place(Part::Wire(0, 0)));
    assert!(place(Part::Wire(0, 0)) < place(Part::Unit(1)));
    // What led to a modulator goes with it.
    all.remove(a);
    assert!(all.valid() && all.get(c).unwrap().routes.is_empty());
    assert_eq!(all.get(c).unwrap().inputs, [None; 2]);
    // Identities are never used again.
    let d = all.add(Modulator::new(Kind::Macro, Home::Track))?;
    assert_eq!(d, 4);
    Ok(())
}
#[test]
fn modulators_are_kept_moved_and_changed() -> Result<()> {
    let mut all = Modulators::default();
    let mut ids = vec![];
    for (i, kind) in Kind::ALL.into_iter().enumerate() {
        let home = [Home::Track, Home::Module(3)][i % 2];
        ids.push(all.add(Modulator::new(kind, home))?);
    }
    all.get_mut(ids[0]).unwrap().name = "Wobble".into();
    all.get_mut(ids[4]).unwrap().params[STEP_HEAD + 40] = 0.75;
    all.get_mut(ids[6]).unwrap().key = 3;
    all.connect(ids[9], 1, Param::Volume, -0.25, "Mixer • Volume".into())?;
    let route = all.connect(ids[0], 0, Param::Send(2), 1., "Send".into())?;
    let to = Param::Route {
        modulator: ids[0],
        route,
    };
    all.connect(ids[7], 0, to, 0.1, "Amount".into())?;
    assert!(all.valid());
    let text = serde_json::to_string(&all)?;
    assert_eq!(serde_json::from_str::<Modulators>(&text)?, all);
    // Only what differs is written.
    let bare = serde_json::to_string(&Modulator::new(Kind::Steps, Home::Track))?;
    assert_eq!(bare, r#"{"id":0,"kind":"Steps","home":"Track"}"#);
    // The same amount twice is one route.
    all.connect(ids[9], 1, Param::Volume, 0.5, String::new())?;
    assert_eq!(all.get(ids[9]).unwrap().routes.len(), 1);
    all.connect(ids[9], 0, Param::Volume, 0.5, String::new())?;
    assert_eq!(all.get(ids[9]).unwrap().routes.len(), 2);
    assert!(all
        .connect(ids[8], 1, Param::Volume, 0.5, String::new())
        .is_err());
    // Moving keeps to the row of its home.
    let row = |all: &Modulators| all.of(Home::Track).map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(row(&all)[..3], [1, 3, 5]);
    assert!(all.shift(3, -1) && !all.shift(3, -1));
    assert_eq!(row(&all)[..3], [3, 1, 5]);
    // Another kind keeps its routes, with outputs it has.
    all.retype(ids[9], Kind::Lfo);
    let m = all.get(ids[9]).unwrap();
    assert!(m.kind == Kind::Lfo && m.routes.len() == 2 && m.routes[0].output == 0);
    assert_eq!(m.params.len(), Kind::Lfo.specs().len());
    assert_eq!(all.title(ids[0]), "Wobble");
    assert_eq!(all.title(ids[9]), "LFO 2");
    assert!(all.disconnect(ids[0], route));
    assert!(all.get(ids[7]).unwrap().routes.is_empty());
    assert!(all.valid());
    Ok(())
}
#[test]
fn damaged_modulators_are_refused() -> Result<()> {
    let good = {
        let mut all = Modulators::default();
        all.add(unit(Kind::Lfo, &[]))?;
        all.connect(1, 0, Param::Volume, 0.5, "Volume".into())?;
        all
    };
    assert!(good.valid());
    let bad = |f: &dyn Fn(&mut Modulators)| {
        let mut all = good.clone();
        f(&mut all);
        assert!(!all.valid());
    };
    bad(&|a| a.list[0].id = 0);
    bad(&|a| a.list[0].id = 9);
    bad(&|a| a.list[0].params[2] = f32::NAN);
    bad(&|a| a.list[0].params[0] = 1.5);
    bad(&|a| a.list[0].params[0] = 99.);
    bad(&|a| a.list[0].routes[0].amount = 1.01);
    bad(&|a| a.list[0].routes[0].amount = f32::NAN);
    bad(&|a| a.list[0].routes[0].output = 1);
    bad(&|a| a.list[0].routes[0].to = knob(1, Kind::Lfo, 2));
    bad(&|a| a.list.push(a.list[0].clone()));
    bad(&|a| a.list = vec![a.list[0].clone(); MAX_MODULATORS + 1]);
    // Kinds may gain settings, but a file with more than there are is damaged.
    let long = r#"{"id":1,"kind":"Velocity","params":[0.0,1.0]}"#;
    assert!(serde_json::from_str::<Modulator>(long).is_err());
    let short = r#"{"id":1,"kind":"Lfo","params":[2.0]}"#;
    let m: Modulator = serde_json::from_str(short)?;
    assert!(m.params.len() == Kind::Lfo.specs().len() && m.params[0] == 2. && m.on);
    Ok(())
}
#[test]
fn every_setting_fits_its_range() {
    for kind in Kind::ALL {
        let m = Modulator::new(kind, Home::Track);
        assert!(!kind.about().is_empty() && !kind.name().is_empty());
        for (i, s) in kind.specs().iter().enumerate() {
            assert!((s.min..=s.max).contains(&s.default), "{kind:?} {}", s.name);
            assert!((s.value(s.norm(s.default)) - s.default).abs() < 1e-2 * s.max.abs().max(1.));
            assert_eq!(m.param(i), s.default);
        }
        // Settings are named by one byte.
        assert!(kind.specs().len() < 256);
        // Everything at the far ends stays finite and in range.
        for end in [0., 0.37, 1.] {
            let mut b = Bench::new(m.clone());
            for (p, s) in b.m.params.iter_mut().zip(kind.specs()) {
                *p = s.land(end);
            }
            for i in 0..200 {
                if i % 50 == 10 {
                    b.strike(20 + i as u8 / 2, 1 + i as u8 / 2);
                }
                if i % 50 == 40 {
                    b.lift(None);
                }
                let out = b.go([16, 1, 256, 3000][i % 4]);
                let fits = |x: &f32| (-1.0001..=1.0001).contains(x);
                assert!(out.iter().all(fits), "{kind:?}: {out:?}");
            }
        }
    }
}
