// SPDX-License-Identifier: GPL-3.0-or-later
//! What the later kinds give, to the number.
use super::{
    kernel::{curve, scan, Moment, State, Struck, Tag},
    kinds::*,
    *,
};
use crate::{audio::automation::ease, session::{Rate, RATE}};

/// 120 beats a minute.
const TEMPO: f64 = 2. / RATE as f64;
const BEAT: u64 = RATE as u64 / 2;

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
fn ms(ms: u64) -> u64 {
    ms * RATE as u64 / 1000
}
/// A modulator on its own, moved in steps of any size, with what it takes in.
struct Bench {
    m: Modulator,
    s: State,
    frame: u64,
    x: [f32; FEEDS],
}
impl Bench {
    fn new(m: Modulator) -> Self {
        Self {
            m,
            s: State::default(),
            frame: 0,
            x: [0.; FEEDS],
        }
    }
    fn all(&mut self, frames: u64) -> [f32; OUTS] {
        self.frame += frames;
        let (now, kind, p) = (at(self.frame), self.m.kind, &self.m.params);
        self.s.advance(kind, p, &now, frames as f32, &[]);
        if !kind.feeds().is_empty() {
            self.s.join(kind, p, &self.x, [true; FEEDS], &now, 7);
        }
        let mut out = [0.; OUTS];
        let n = kind.outputs().len();
        self.s.give(kind, p, &now, 7, &mut out[..n]);
        // Whoever only wants two gets the same ones.
        let two = self.s.read(kind, p, &now, 7);
        assert_eq!(two, [out[0], if n > 1 { out[1] } else { 0. }]);
        out
    }
    fn go(&mut self, frames: u64) -> f32 {
        self.all(frames)[0]
    }
    /// One after another in ticks, as the engine does.
    fn run(&mut self, frames: u64) -> f32 {
        let mut left = frames;
        while left > 0 {
            let n = left.min(16);
            self.go(n);
            left -= n;
        }
        self.go(0)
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
    fn nth(&mut self, count: u32, place: u8, channel: u8) {
        self.strike(60, 100);
        self.s.tell(Tag {
            count,
            place,
            channel,
        });
    }
    fn lift(&mut self) {
        self.s.lift(self.m.kind, &self.m.params, None);
    }
}
#[track_caller]
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 3e-4, "{a} is not {b}");
}
/// One value, however the way to it is divided.
#[track_caller]
fn reads(m: &Modulator, frame: u64, note: bool, want: f32) {
    for step in [frame.max(1), 16, 7, 256] {
        let mut b = Bench::new(m.clone());
        b.go(0);
        if note {
            b.strike(60, 100);
        }
        let mut left = frame;
        while left > 0 {
            let n = step.min(left);
            b.go(n);
            left -= n;
        }
        near(b.go(0), want);
    }
}
fn points(m: &mut Modulator, all: &[[f32; 3]]) {
    let head = m.kind.rows().unwrap().head;
    m.params[0] = all.len() as f32 - 1.;
    for (i, p) in all.iter().enumerate() {
        m.params[head + i * 3..][..3].copy_from_slice(p);
    }
}

#[test]
fn a_drawn_curve_goes_through_its_points() {
    let all = [0.25, 0.2, 0., 0.5, 1., -0.5, 0.75, 0., 0., 0.75, 0.6, 0.];
    // Its ends extend, a step stands where two points share a place.
    for (x, want) in [
        (0., 0.2),
        (0.25, 0.2),
        (0.375, 0.6),
        (0.5, 1.),
        (0.75, 0.6),
        (1., 0.6),
    ] {
        near(curve(&all, 4, x), want);
    }
    near(curve(&all, 4, 0.6), 1. - ease(0.4, -0.5));
    // A place that lies before the last one counts as that.
    let back = [0.5, 0., 0., 0.2, 1., 0., 1., 1., 0.];
    near(curve(&back, 3, 0.4), 0.);
    near(curve(&back, 3, 0.5), 1.);

    let mut m = unit(Kind::Drawn, &[("Rate", 2.), ("Range", 1.)]);
    points(&mut m, &[[0., 0., 0.], [0.25, 1., 0.], [1., 0.25, 0.]]);
    let cycle = RATE as u64 / 2;
    for (k, want) in [(0, 0.), (1, 0.5), (2, 1.), (5, 0.625), (8, 0.), (9, 0.5)] {
        reads(&m, cycle * k / 8, false, want);
    }
    // In beats, to both sides, once, and there and back.
    let beats = m.clone().with(&[("Clock", 1.), ("Range", 0.)]);
    reads(&beats, BEAT / 8, false, 0.);
    let once = m.clone().with(&[("Play", 1.)]);
    reads(&once, cycle * 3, false, 0.25);
    let back = m.clone().with(&[("Play", 2.)]);
    reads(&back, cycle + cycle * 3 / 4, false, 1.);
    // With each note it starts again, or somewhere that the note decides.
    let mut b = Bench::new(m.clone().with(&[("Start", 1.)]));
    b.go(12_345);
    b.strike(60, 90);
    near(b.go(cycle / 8), 0.5);
    let mut seen = vec![];
    for key in [50, 61, 72] {
        let mut b = Bench::new(m.clone().with(&[("Start", 2.)]));
        b.strike(key, 90);
        seen.push(b.go(0));
        let mut again = Bench::new(b.m.clone());
        again.strike(key, 90);
        assert_eq!(again.go(0), b.go(0));
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2], "{seen:?}");
    // Smoothed, it takes a step by and by.
    let mut m = unit(Kind::Drawn, &[("Range", 1.), ("Smooth", 10.)]);
    points(&mut m, &[[0., 0., 0.], [0.5, 0., 0.], [0.5, 1., 0.]]);
    let mut b = Bench::new(m);
    b.run(RATE as u64 / 2 - 16);
    near(b.go(0), 0.);
    let after = b.run(16 + 480);
    assert!((after - (1. - (-1f32).exp())).abs() < 0.02, "{after}");
}
#[test]
fn points_are_added_moved_and_removed_without_a_trace() -> Result<()> {
    let mut m = Modulator::new(Kind::Drawn, Home::Track);
    m.id = 1;
    let fresh = m.clone();
    // On the line, nothing changes.
    assert_eq!(m.point_add(0.25, None), Some(1));
    assert_eq!((m.used(), m.point(1)), (4, [0.25, 0.5, 0.]));
    assert_eq!(m.point_add(1., Some(0.7)), Some(4));
    m.point_move(1, 0.9, 2.);
    // Not beyond the next one.
    assert_eq!(m.point(1), [0.5, 1., 0.]);
    assert!(m.valid());
    assert!(m.point_remove(1) && m.point_remove(3) && !m.point_remove(9));
    assert_eq!(m, fresh);
    assert_eq!(serde_json::to_string(&m)?, serde_json::to_string(&fresh)?);
    assert!(m.point_remove(1) && !m.point_remove(0));
    while m.point_add(0.5, None).is_some() {}
    assert_eq!(m.used(), POINTS);
    assert!(m.valid());
    Ok(())
}
#[test]
fn a_path_goes_through_its_segments_and_loops_both_ways() {
    let m = |more: &[(&str, f32)]| {
        unit(
            Kind::Path,
            &[
                ("Segments", 3.),
                ("Start level", 0.2),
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
        )
        .with(more)
    };
    for (at, want) in [(0, 0.2), (50, 0.6), (100, 1.), (250, 0.3), (900, 0.5)] {
        reads(&m(&[]), ms(at), true, want);
    }
    // Twice as fast, and as slow as the song is.
    reads(&m(&[("Time scale", 2.)]), ms(25), true, 0.6);
    let mut slow = Bench::new(m(&[("Times", 1.)]));
    slow.go(0);
    slow.strike(60, 100);
    let now = Moment {
        tempo: TEMPO / 2.,
        bend: 0.,
        ..at(ms(100))
    };
    let (kind, p) = (slow.m.kind, slow.m.params.clone());
    slow.s.advance(kind, &p, &now, ms(100) as f32, &[]);
    near(slow.s.read(kind, &p, &now, 0)[0], 0.6);
    // Second and third again and again, or there and back.
    let part = [("Loop from", 1.), ("Loop to", 2.)];
    let held = m(&part).with(&[("Loop", 1.)]);
    for (at, want) in [(300, 0.6), (350, 0.3), (400, 0.), (500, 0.6), (550, 0.3)] {
        reads(&held, ms(at), true, want);
    }
    let there = held.clone().with(&[("Loop way", 1.)]);
    for (at, want) in [
        (300, 0.6),
        (350, 0.3),
        (400, 0.),
        (450, 0.5),
        (500, 1.),
        (550, 0.5),
        (600, 0.),
        (650, 0.3),
    ] {
        reads(&there, ms(at), true, want);
    }
    // The key comes up: down from here, or on to the end.
    let mut b = Bench::new(held.clone());
    b.strike(60, 100);
    near(b.go(ms(350)), 0.3);
    b.lift();
    near(b.go(ms(50)), 0.15);
    near(b.go(ms(60)), 0.);
    let mut b = Bench::new(held.with(&[("Key up", 1.)]));
    b.strike(60, 100);
    b.go(ms(350));
    b.lift();
    near(b.go(ms(50)), 0.);
    near(b.go(ms(500)), 0.5);
    // Only the first of several notes starts it.
    let mut b = Bench::new(m(&[("Start", 1.)]));
    b.strike(60, 100);
    b.go(ms(50));
    b.strike(64, 100);
    near(b.go(ms(50)), 1.);
    // To both sides it rests in the middle.
    let wide = m(&[("Range", 0.)]);
    reads(&wide, ms(100), false, 0.);
    reads(&wide, ms(100), true, 1.);
}
#[test]
fn a_path_that_runs_with_the_song_is_the_same_from_anywhere() {
    let m = unit(
        Kind::Path,
        &[
            ("Segments", 1.),
            ("Start", 2.),
            ("Loop", 2.),
            ("Loop to", 1.),
            ("1 Time", 100.),
            ("1 Level", 1.),
            ("2 Time", 150.),
            ("2 Level", 0.),
        ],
    );
    let mut on = Bench::new(m.clone());
    for k in 0..400u64 {
        let want = on.go(if k == 0 { 0 } else { 777 });
        let mut from = Bench::new(m.clone());
        from.frame = k * 777;
        near(from.go(0), want);
    }
    // Hours in it does not count every round, and a jump back is noticed.
    let mut late = Bench::new(m.clone());
    late.frame = ms(250) * 1_000_000 + ms(50);
    near(late.go(0), 0.5);
    late.frame = ms(100) - 16;
    near(late.go(16), 1.);
}
#[test]
fn a_scan_moves_from_shape_to_shape() {
    for (position, t, want) in [
        (0., 0.25, 1.),
        (1. / 3., 0.125, 0.5),
        (2. / 3., 0.25, -0.5),
        (1., 0.25, 1.),
        (1., 0.75, -1.),
        // Halfway between a sine and a triangle.
        (1. / 6., 0.125, (0.5f32.sqrt() + 0.5) / 2.),
    ] {
        near(scan(0, position, t), want);
    }
    // The third harmonic, a narrow pulse and four stairs.
    near(scan(1, 2. / 7., 0.25), -1.);
    near(scan(2, 1., 0.04), 1.);
    near(scan(2, 1., 0.06), -1.);
    near(scan(3, 0.4, 0.3), -1. / 3.);
    for set in 0..SETS.len() {
        for i in 0..=40 {
            for k in 0..64 {
                let v = scan(set, i as f32 / 40., k as f32 / 64.);
                assert!((-1. ..=1.).contains(&v), "{set} {i} {k}: {v}");
            }
        }
        // It moves without steps from one shape to the next.
        let part = |p: f32| scan(set, p, 0.37);
        let steps =
            (0..2000).map(|i| (part(i as f32 / 2000.) - part((i + 1) as f32 / 2000.)).abs());
        assert!(steps.fold(0., f32::max) < 0.02, "{set}");
    }
    let m = unit(Kind::Scan, &[("Position", 2. / 3.), ("Rate", 4.)]);
    for (at, want) in [(0, -1.), (1, -0.5), (3, 0.5), (5, -0.5)] {
        reads(&m, RATE as u64 / 16 * at, false, want);
    }
    let noted = m.with(&[("Start", 1.), ("Range", 1.)]);
    let mut b = Bench::new(noted);
    b.go(1234);
    b.strike(60, 1);
    near(b.go(RATE as u64 / 8), 0.5);
}
#[test]
fn vibrato_waits_grows_and_listens_to_pressure() {
    let m = unit(
        Kind::Vibrato,
        &[("Rate", 5.), ("Delay", 200.), ("Fade in", 400.)],
    );
    reads(&m, ms(199), true, 0.);
    // It begins at its root when the delay is over.
    reads(&m, ms(250), true, 0.125);
    reads(&m, ms(350), true, -0.375);
    reads(&m, ms(650), true, 1.);
    let tremolo = m.clone().with(&[("Style", 1.), ("Depth", 0.5)]);
    reads(&tremolo, ms(650), true, 0.);
    reads(&tremolo, ms(750), true, -0.5);
    let mut b = Bench::new(m.with(&[("By pressure", 1.)]));
    b.strike(60, 90);
    near(b.go(ms(650)), 0.);
    b.s.feel([0.6, 0.]);
    near(b.run(ms(200)), 0.6);
}
#[test]
fn a_swinging_lfo_is_late_on_every_second_part() {
    let m = |more: &[(&str, f32)]| {
        unit(
            Kind::Swung,
            &[("Shape", 2.), ("Length", 8.), ("Swing", 0.5)],
        )
        .with(more)
    };
    // An eighth is half a beat. The second one of a pair begins at 3/4 of it.
    for (part, want) in [(0, -1.), (3, 0.), (5, 0.6667), (6, -1.), (7, 0.), (8, -1.)] {
        reads(&m(&[]), BEAT * part / 8, false, want);
    }
    let even = m(&[("Swing", 0.)]);
    for part in 0..16 {
        reads(&even, BEAT / 8 * part, false, -1. + 0.5 * (part % 4) as f32);
    }
    // Three in the time of one.
    let three = even.clone().with(&[("Repeats", 2.)]);
    reads(&three, BEAT / 4, false, 0.);
    // It is the swing that notes have.
    let track = crate::session::notefx::Timing::new(120, 60, None, Rate::FILE);
    let late = track.frame(crate::session::STEP as i64 * crate::session::notefx::SUB);
    let same = m(&[("Swing", 0.6), ("Swung", 0.), ("Length", 5.)]);
    reads(&same, late + 1, false, -1. + 2. / 2400.);
}
#[test]
fn an_envelope_begins_when_the_key_comes_up() {
    let m = unit(
        Kind::After,
        &[
            ("Attack", 100.),
            ("Hold", 50.),
            ("Decay", 100.),
            ("Fall bend", 0.),
        ],
    );
    let mut b = Bench::new(m);
    b.strike(60, 100);
    near(b.go(ms(500)), 0.);
    b.lift();
    near(b.go(ms(50)), 0.5);
    near(b.go(ms(80)), 1.);
    near(b.go(ms(70)), 0.5);
    near(b.go(ms(70)), 0.);
}
#[test]
fn delays_and_overlaps_of_the_first_envelopes() {
    let m = unit(
        Kind::Adsr,
        &[("Attack", 100.), ("Sustain", 1.), ("Delay", 50.)],
    );
    for (at, want) in [(0, 0.), (50, 0.), (100, 0.5), (150, 1.)] {
        reads(&m, ms(at), true, want);
    }
    let two = |overlap: f32| {
        let m = unit(Kind::Ahdsr, &[("Attack", 100.), ("Overlap", overlap)]);
        let mut b = Bench::new(m);
        b.strike(60, 90);
        near(b.go(ms(50)), 0.5);
        b.strike(64, 90);
        b.go(ms(25))
    };
    near(two(0.), 0.625);
    near(two(1.), 0.75);
}
#[test]
fn notes_of_another_track_start_an_envelope_on_their_frames() {
    let m = unit(
        Kind::Cue,
        &[
            ("Attack", 1.),
            ("Decay", 1.),
            ("Sustain", 0.5),
            ("Release", 1.),
            ("Fall bend", 0.),
        ],
    );
    let mut mouth = Mouth::new();
    mouth.say(
        &[(10, 60, 127), (40, 64, 64), (90, 60, 0), (200, 64, 0)],
        256,
        false,
    );
    let words: Vec<f32> = mouth.words().collect();
    assert_eq!((words[9], words[10], words[39]), (0., 1., 1.));
    assert_eq!(
        (words[40], words[199], words[200]),
        (-64. / 127., -64. / 127., 0.)
    );
    mouth.told();
    assert_eq!(mouth.words().count(), 0);
    // However many frames are heard at once.
    for part in [1, 7, 16, 256] {
        let mut s = State::default();
        let mut seen = vec![];
        for heard in words.chunks(part) {
            s.advance(m.kind, &m.params, &Moment::default(), 0., heard);
            seen.push(s.read(m.kind, &m.params, &Moment::default(), 0)[0]);
        }
        let last = |frame: usize| seen[frame.div_ceil(part).min(seen.len()) - 1];
        if part == 1 {
            near(last(10 + 24), 0.5);
            // Struck again at 30 of 48 frames, it goes on from there.
            near(last(40), 0.625);
            near(last(40 + 24), 0.8125);
            near(last(200), 0.5);
            near(last(200 + 24), 0.25);
        }
        near(last(256), 0.);
    }
    // Soft notes count for less, if they are asked to.
    let soft = m.with(&[("By velocity", 1.), ("Sustain", 1.)]);
    let mut s = State::default();
    s.advance(
        soft.kind,
        &soft.params,
        &Moment::default(),
        0.,
        &[0.25; 256],
    );
    near(
        s.read(soft.kind, &soft.params, &Moment::default(), 0)[0],
        0.25,
    );
}
#[test]
fn ramps_run_once_or_again_from_their_own_beginning() {
    let m = unit(Kind::Ramp, &[("Time", 1000.), ("Delay", 100.)]);
    for (at, want) in [(100, 0.), (350, 0.25), (1100, 1.), (5000, 1.)] {
        reads(&m, ms(at), false, want);
    }
    let down = m.clone().with(&[("Direction", 1.), ("Bend", 0.5)]);
    reads(&down, ms(600), false, 1. - ease(0.5, 0.5));
    let again = m.clone().with(&[("Play", 1.), ("Range", 0.)]);
    reads(&again, ms(1600), false, 0.);
    reads(&again, ms(2350), false, -0.5);
    // Two bars of the song, from wherever it is.
    let song = [("Start", 2.), ("Count in", 1.), ("Lengths", 1.)];
    let song = m.clone().with(&song).with(&[("Delay", LEAST)]);
    let mut b = Bench::new(song);
    b.frame = BEAT * 6;
    near(b.go(0), 0.75);
    // With each note, and whenever something rises.
    let mut b = Bench::new(m.clone().with(&[("Start", 1.), ("Delay", LEAST)]));
    b.go(7);
    b.strike(60, 90);
    near(b.go(ms(500)), 0.5);
    b.strike(60, 90);
    near(b.go(ms(250)), 0.25);
    b.x[0] = 1.;
    near(b.go(16), 0.);
    near(b.go(ms(250)), 0.25);
    b.x[0] = 0.;
    b.go(16);
    b.x[0] = 0.6;
    near(b.go(16), 0.);
}
#[test]
fn blends_give_every_corner_its_part() {
    let m = |more: &[(&str, f32)]| {
        let values = [("Corner 1", 0.), ("Corner 2", 0.2), ("Corner 3", -0.4)];
        unit(Kind::Blend, &values).with(more)
    };
    let at = |m: Modulator| Bench::new(m).all(0);
    let out = at(m(&[("Across", 0.25), ("Up", 0.)]));
    near(out[0], 0.05);
    assert_eq!((out[1], out[3], out[4]), (0., 0., 0.));
    let out = at(m(&[("Across", 0.5), ("Up", 0.5)]));
    near(out[0], 0.2);
    near(out[2], 0.05);
    near(out[4], 0.25);
    // Along a line only two of them count.
    let out = at(m(&[("Layout", 0.), ("Across", 0.5)]));
    near(out[0], -0.1);
    near(out[3], -0.2);
    // Around the square, and all alike in the middle.
    let eight = |x: f32, y: f32| {
        at(unit(
            Kind::Blend,
            &[("Corners", 1.), ("Across", x), ("Up", y)],
        ))
    };
    let around = [
        [0., 0.],
        [0.5, 0.],
        [1., 0.],
        [1., 0.5],
        [1., 1.],
        [0.5, 1.],
        [0., 1.],
        [0., 0.5],
    ];
    for (i, [x, y]) in around.into_iter().enumerate() {
        let out = eight(x, y);
        for k in 0..CORNERS {
            near(out[k + 1], f32::from(k == i));
        }
        let p = unit(Kind::Blend, &[("Corners", 1.)]).params;
        assert_eq!(super::kernel::corner(&p, i), [x, y]);
    }
    for i in 0..=20 {
        for k in 0..=20 {
            let out = eight(i as f32 / 20., k as f32 / 20.);
            near(out[1..].iter().sum(), 1.);
        }
    }
    let out = eight(0.5, 0.5);
    assert!(out[1..9].iter().all(|w| (w - 0.125).abs() < 1e-6));
}
#[test]
fn steps_have_amounts_of_their_own_and_glide_between_them() {
    let m = |more: &[(&str, f32)]| unit(Kind::Sets, &[("Steps", 3.), ("Step 2", -0.5)]).with(more);
    let step = BEAT / 4;
    let on = |out: [f32; OUTS]| -> Vec<f32> { out[..5].to_vec() };
    let song = |at: u64| on(Bench::new(m(&[])).all(at));
    assert_eq!(song(0), [1., 0., 0., 0., 0.]);
    assert_eq!(song(step), [0., -0.5, 0., 0., 0.]);
    assert_eq!(song(step * 4 + 9), [1., 0., 0., 0., 0.]);
    assert_eq!(
        on(Bench::new(m(&[("Direction", 1.)])).all(step)),
        [0., 0., 1., 0., 0.]
    );
    // Half of the way between two of them.
    let mut b = Bench::new(m(&[("Glide time", 10.)]));
    b.run(step - 16);
    let out = b.all(16);
    near(out[0], 1. - 16. / 480.);
    let out = b.all(224);
    near(out[0], 0.5);
    near(out[1], -0.25);
    near(b.all(480)[0], 0.);
    // With notes one after another, and with something that rises.
    let mut b = Bench::new(m(&[("Goes on", 2.)]));
    for (count, step) in [(1, 0), (2, 1), (4, 3), (5, 0)] {
        b.nth(count, 0, 0);
        let out = b.all(16);
        assert!(out[step] != 0. && out.iter().filter(|x| **x != 0.).count() == 1);
    }
    let mut b = Bench::new(m(&[("Goes on", 3.)]));
    for k in 0..9usize {
        b.x[0] = f32::from(k % 2 == 1);
        let out = b.all(16);
        assert!(out[k.div_ceil(2) % 4] != 0., "{k}: {out:?}");
    }
    let mut b = Bench::new(m(&[("Goes on", 1.)]));
    b.go(1000);
    b.strike(60, 90);
    assert_eq!(on(b.all(step - 1))[0], 1.);
    assert_eq!(on(b.all(1))[1], -0.5);
}
#[test]
fn a_sound_goes_through_gain_filter_and_size() {
    let hear = |set: &[(&str, f32)], x: &[f32], part: usize| {
        let m = unit(Kind::Signal, set);
        let mut s = State::default();
        let mut out = vec![];
        for x in x.chunks(part) {
            s.wave(&m.params, x, |_, y| out.push(y));
        }
        assert_eq!(s.read(m.kind, &m.params, &at(0), 0)[0], out[out.len() - 1]);
        out
    };
    let x: Vec<f32> = (0..600).map(|i| (i as f32 * 0.3).sin() * 0.4).collect();
    assert_eq!(hear(&[], &x, 600), x);
    let twice = 10f32.powf(12. / 20.);
    let loud = hear(&[("Gain", 12.)], &x, 7);
    assert!(loud
        .iter()
        .zip(&x)
        .all(|(y, x)| *y == (x * twice).clamp(-1., 1.)));
    let size = hear(&[("Keeps", 1.)], &x, 16);
    assert!(size.iter().zip(&x).all(|(y, x)| *y == x.abs()));
    // Two poles, whatever the size of a part.
    let low = [("Filter", 1.), ("Cutoff", 200.)];
    let (a, b) = (hear(&low, &x, 600), hear(&low, &x, 16));
    assert_eq!(a, b);
    let pole = 1. - (-std::f32::consts::TAU * 200. / RATE as f32).exp();
    let step = hear(&low, &[1.; 3], 3);
    near(step[0], pole * pole);
    near(step[1], pole * pole * (1. + 2. * (1. - pole)));
    let top = |x: &[f32]| x[300..].iter().fold(0f32, |a, b| a.max(b.abs()));
    assert!(top(&a) < top(&x) * 0.05);
}
#[test]
fn notes_choose_among_twelve_sixteen_and_their_places() {
    let mut names = unit(Kind::Pitches, &[("Smooth", 10.)]);
    for i in 0..12 {
        names.params[i] = i as f32 / 12. - 0.5;
    }
    let mut b = Bench::new(names.clone());
    b.strike(62, 90);
    let out = b.all(0);
    near(out[0], names.params[2]);
    near(out[3], names.params[2]);
    // On the way to the next one, both count.
    b.s.slide(69.);
    let out = b.all(240);
    near(out[0], (names.params[2] + names.params[9]) / 2.);
    near(out[3], names.params[2] / 2.);
    near(out[10], names.params[9] / 2.);
    near(b.all(240)[3], 0.);
    b.lift();
    near(b.go(480), names.params[9]);
    let mut b = Bench::new(names.with(&[("Key up", 1.), ("Smooth", LEAST)]));
    b.strike(62, 90);
    b.go(16);
    b.lift();
    assert!(b.all(16).iter().all(|x| *x == 0.));

    let mut channel = unit(Kind::Channel, &[("Where unknown", 4.)]);
    (channel.params[2], channel.params[4]) = (0.3, -0.7);
    let mut b = Bench::new(channel);
    b.nth(1, 0, 2);
    let out = b.all(0);
    assert_eq!((out[0], out[3], out[5]), (0.3, 0.3, 0.));
    b.nth(2, 0, Tag::UNKNOWN);
    let out = b.all(0);
    assert_eq!((out[0], out[3], out[5]), (-0.7, 0., -0.7));

    let voice = |set: &[(&str, f32)], place: u8| {
        let mut b = Bench::new(unit(Kind::Voice, set));
        b.nth(place as u32 + 1, place, 0);
        b.all(0)
    };
    near(voice(&[("Spread", 0.)], 1)[0], 1. / 3.);
    near(voice(&[], 0)[0], -1.);
    near(voice(&[], 9)[0], 1.);
    near(voice(&[("Spread", 2.)], 3)[0], 0.125);
    near(voice(&[("Spread", 3.)], 2)[0], 1. / 3.);
    let drawn = [("Spread", 4.), ("Voice 3", 0.4)];
    let out = voice(&drawn, 2);
    assert_eq!((out[0], out[3], out[2]), (0.4, 0.4, 0.));
    near(voice(&[("Counts", 1.), ("Voices", 2.)], 4)[0], 0.);
    near(voice(&[("Voices", 0.)], 0)[0], 0.);
}
#[test]
fn notes_are_counted() {
    let count = |set: &[(&str, f32)], n: u32| {
        let mut b = Bench::new(unit(Kind::Count, set));
        b.nth(n, 0, 0);
        b.go(50)
    };
    let four = [("Steps", 3.)];
    let seen: Vec<f32> = (1..=6).map(|n| count(&four, n)).collect();
    for (a, b) in seen
        .into_iter()
        .zip([0., 1. / 3., 2. / 3., 1., 0., 1. / 3.])
    {
        near(a, b);
    }
    near(count(&[("Steps", 3.), ("Notes each", 1.)], 4), 1. / 3.);
    near(count(&[("Steps", 3.), ("Direction", 1.)], 1), 1.);
    near(count(&[("Steps", 3.), ("Direction", 2.)], 6), 1. / 3.);
    let drawn = [
        ("Steps", 3.),
        ("Values", 1.),
        ("Step 2", 0.9),
        ("Range", 0.),
    ];
    near(count(&drawn, 2), 0.8);
    let two = [("Every", 1.), ("Rise", 10.)];
    let turn = |set: &[(&str, f32)], n: u32| {
        let mut b = Bench::new(unit(Kind::Toggle, set));
        b.nth(n, 0, 0);
        b.go(0)
    };
    let seen: Vec<f32> = (1..=6).map(|n| turn(&two, n)).collect();
    assert_eq!(seen, [0., 1., 1., 0., 0., 1.]);
    assert_eq!((turn(&[], 1), turn(&[], 2)), (1., 0.));
    assert_eq!(turn(&[("Begins", 1.)], 1), 0.);
}
#[test]
fn curves_reshape_what_comes_in() {
    let mut m = Modulator::new(Kind::Reshape, Home::Track);
    points(&mut m, &[[0., 1., 0.], [0.5, 0.5, 0.], [1., 0.5, 0.]]);
    let read = |m: &Modulator, x: f32| {
        let mut b = Bench::new(m.clone());
        b.x[0] = x;
        b.go(0)
    };
    near(read(&m, -1.), 1.);
    near(read(&m, -0.5), 0.5);
    near(read(&m, 0.7), 0.);
    let one = m.clone().with(&[("Reads", 1.), ("Range", 1.)]);
    near(read(&one, 0.25), 0.75);
    let struck = |source: f32, key: u8, velocity: u8| {
        let mut b = Bench::new(one.clone().with(&[("Take in", source)]));
        b.strike(key, velocity);
        b.go(16)
    };
    near(struck(1., 32, 1), 1. - 32. / 127.);
    near(struck(2., 1, 32), 1. - 32. / 127.);
}
#[test]
fn values_are_held_chosen_mixed_and_compared() {
    // At a rate it takes a value on the tick that a step begins.
    let mut b = Bench::new(unit(Kind::Hold, &[("Rate", 10.)]));
    for tick in 0..900u64 {
        b.x[0] = (tick as f32 / 900.) * 2. - 1.;
        let y = b.go(if tick == 0 { 0 } else { 16 });
        let first = (tick * 16 / 4800 * 4800).div_ceil(16);
        near(y, (first as f32 / 900.) * 2. - 1.);
    }
    let mut b = Bench::new(unit(Kind::Hold, &[("Sample", 1.)]));
    b.x[0] = 0.3;
    near(b.go(0), 0.3);
    b.x[0] = 0.8;
    near(b.go(99), 0.3);
    b.strike(60, 90);
    near(b.go(16), 0.8);
    let mut b = Bench::new(unit(Kind::Hold, &[("Sample", 2.), ("Smooth", 10.)]));
    b.go(0);
    (b.x[0], b.x[1]) = (1., 1.);
    near(b.go(480), 1. - (-1f32).exp());
    b.x[0] = -1.;
    near(b.go(48_000), 1.);
    // It has to fall before it can rise again.
    b.x[1] = 0.47;
    b.go(16);
    b.x[1] = 1.;
    near(b.go(48_000), 1.);
    b.x[1] = 0.2;
    b.go(16);
    b.x[1] = 1.;
    near(b.go(48_000), -1.);

    let choose = |set: &[(&str, f32)]| {
        let mut b = Bench::new(unit(Kind::Select, set));
        b.x = [0.1, 0.2, 0.3, 0.4];
        b.go(0)
    };
    near(choose(&[("Choice", 0.3)]), 0.2);
    near(choose(&[("Choice", 1.)]), 0.4);
    near(choose(&[("Choice", 0.5), ("Between", 1.)]), 0.25);
    near(choose(&[("Choice", 1.), ("Choices", 0.)]), 0.2);
    let mix = |set: &[(&str, f32)]| {
        let mut b = Bench::new(unit(Kind::Mix, set));
        b.x = [0.1, 0.2, 0.3, 0.4];
        b.go(0)
    };
    near(mix(&[]), 1.);
    near(mix(&[("Level 4", -1.), ("Level 1", 0.5)]), 0.15);
    near(mix(&[("Sum", 1.)]), 0.25);

    let mut b = Bench::new(unit(Kind::Compare, &[("Threshold", 0.), ("Gap", 0.4)]));
    for (x, want) in [
        (0.1, 0.),
        (0.21, 1.),
        (0., 1.),
        (-0.19, 1.),
        (-0.21, 0.),
        (0.19, 0.),
    ] {
        b.x[0] = x;
        assert_eq!(b.go(16), want, "{x}");
    }
    let mut b = Bench::new(unit(Kind::Compare, &[("On when", 1.), ("Fall", 10.)]));
    near(b.go(0), 1.);
    b.x[0] = 1.;
    near(b.go(120), 0.75);
    let mut b = Bench::new(unit(Kind::Toggle, &[("Turn with", 1.), ("Every", 1.)]));
    let mut seen = vec![];
    for k in 0..9 {
        b.x[0] = f32::from(k % 2 == 1);
        seen.push(b.go(16));
    }
    assert_eq!(seen, [0., 0., 0., 1., 1., 1., 1., 0., 0.]);
}
#[test]
fn the_song_and_the_project_are_read_as_they_are_told() {
    let mut b = Bench::new(unit(Kind::Song, &[("Bars", 3.)]));
    b.s.place(0.25, 5.5, 22.25, 90., [true, false]);
    let out = b.all(0);
    for (y, want) in out.into_iter().zip([0.25, 0.375, 0.25, 0.25, 1.]) {
        near(y, want);
    }
    b.s.place(0., 0., 0., 90., [false, true]);
    assert_eq!(b.all(0)[4..6], [0., 1.]);
    let mut b = Bench::new(unit(Kind::Global, &[("Smooth", 10.), ("Range", 0.)]));
    b.s.supply(0.75);
    near(b.go(0), 0.5);
    b.s.supply(0.);
    near(b.go(480), -1. + 1.5 * (-1f32).exp());
    let mut b = Bench::new(unit(
        Kind::Voicing,
        &[
            ("Mode", 0.5),
            ("Glide", -0.2),
            ("Detune", 0.8),
            ("Detune by", 2.),
        ],
    ));
    b.nth(1, 7, 0);
    let out = b.all(0);
    assert_eq!(out[..3], [0.5, -0.2, 0.8]);
    b.nth(1, 0, 0);
    assert_eq!(b.all(0)[2], 0.);
}
#[test]
fn older_files_read_as_before_and_new_inputs_are_kept() -> Result<()> {
    // As written before there were delays, more inputs and more outputs.
    let text = r#"{"id":3,"kind":"Adsr","home":"Track","params":[10.0],"routes":[{"id":1,"to":"Volume","amount":0.5}]}"#;
    let m: Modulator = serde_json::from_str(text)?;
    assert_eq!(serde_json::to_string(&m)?, text);
    let mut all = Modulators::default();
    let lfo = all.add(Modulator::new(Kind::Lfo, Home::Track))?;
    let mix = all.add(Modulator::new(Kind::Mix, Home::Track))?;
    let from = Some(Input {
        modulator: lfo,
        output: 0,
    });
    all.wire(mix, 3, from)?;
    assert_eq!(all.get(mix).unwrap().fed().count(), 1);
    let text = serde_json::to_string(&all)?;
    assert!(text.contains("more"));
    assert_eq!(serde_json::from_str::<Modulators>(&text)?, all);
    // What it takes in comes first, also through the later inputs.
    let back = Param::Modulator {
        modulator: lfo,
        kind: Kind::Lfo,
        param: 2,
    };
    assert!(all.connect(mix, 0, back, 0.5, String::new()).is_err());
    assert_eq!(all.leading(|p| *p == Param::Volume).list.len(), 0);
    all.connect(mix, 0, Param::Volume, 0.5, String::new())?;
    assert_eq!(all.leading(|p| *p == Param::Volume).list.len(), 2);
    all.remove(lfo);
    assert_eq!(all.get(mix).unwrap().fed().count(), 0);
    Ok(())
}
#[test]
fn every_kind_says_what_it_has() {
    let mut names = std::collections::HashSet::new();
    for kind in Kind::ALL {
        assert!(names.insert(kind.name()), "{kind:?}");
        let n = kind.outputs().len();
        assert!((1..=OUTS).contains(&n) && kind.feeds().len() <= FEEDS);
        let m = Modulator::new(kind, Home::Track);
        if let Some(r) = kind.rows() {
            assert!(m.used() <= r.most && m.used() > 0);
            assert!(r.head + r.most * r.each <= kind.specs().len(), "{kind:?}");
            assert!(r.level < r.each);
        }
        // Those that share a track's ears are never a note's own.
        assert!(!(kind.whole() && m.noted()), "{kind:?}");
        let specs = kind.specs().iter();
        let names: std::collections::HashSet<_> = specs.map(|s| s.name).collect();
        assert_eq!(names.len(), kind.specs().len(), "{kind:?}");
        // Whether a note has its own is settled before anything plays.
        for (i, s) in kind.specs().iter().enumerate() {
            for v in 0..=s.steps() {
                let mut x = m.clone();
                x.params[i] = v as f32;
                assert!(x.noted() == m.noted() || s.fixed, "{kind:?} {}", s.name);
            }
        }
    }
}
#[test]
fn voices_of_a_stack_have_places_of_their_own() {
    let voice = |set: &[(&str, f32)], stack: [u8; 2], seed: u32| {
        let mut b = Bench::new(unit(Kind::Stack, set));
        let note = Struck {
            touch: [0.; 2],
            lift: None,
            stack,
            slice: [0.; 3],
            key: 60.,
            velocity: 0.5,
            seed,
            carry: Default::default(),
        };
        b.s.strike(b.m.kind, &b.m.params, &note, 7);
        let first = b.go(0);
        // It stays there for as long as the voice sounds.
        near(b.go(5_000), first);
        first
    };
    for n in 2..=16u8 {
        for i in 0..n {
            near(voice(&[], [i, n], 1), i as f32 / (n - 1) as f32 * 2. - 1.);
        }
    }
    assert_eq!(voice(&[], [0, 1], 1), 0.);
    let always = [("Spread", 1.), ("Seed", 3.)];
    let anew = [("Spread", 1.), ("Seed", 3.), ("Random", 1.)];
    let all = |set: &[(&str, f32)], note: u32| -> Vec<f32> {
        // Each voice of a stack has a seed of its own.
        (0..16)
            .map(|i| voice(set, [i, 16], note + i as u32))
            .collect()
    };
    let first = all(&always, 100);
    assert!(first.iter().all(|x| (-1. ..=1.).contains(x)));
    assert!(first.iter().any(|x| *x > 0.4) && first.iter().any(|x| *x < -0.4));
    for i in 0..16 {
        assert!((0..i).all(|k| first[k] != first[i]), "{i}");
    }
    assert_eq!(first, all(&always, 9_000), "the same for each note");
    assert_ne!(first, all(&[("Spread", 1.), ("Seed", 4.)], 100));
    assert_ne!(all(&anew, 100), all(&anew, 9_000));
    assert_eq!(all(&anew, 100), all(&anew, 100));
    let drawn = [("Spread", 2.), ("Voice 1", 0.3), ("Voice 16", -0.8)];
    assert_eq!(voice(&drawn, [0, 1], 1), 0.3);
    assert_eq!(voice(&drawn, [15, 16], 1), -0.8);
    // Where a whole track listens there is no stack.
    for set in [&[][..], &always, &drawn] {
        assert_eq!(voice(set, [0, 0], 1), 0.);
    }
}
