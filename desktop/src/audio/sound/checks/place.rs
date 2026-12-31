// SPDX-License-Identifier: GPL-3.0-or-later
use super::{super::place, *};

fn nudge(set: &[(&str, f32)]) -> Module {
    named(Kind::Nudge, set)
}
/// How many frames later than the input the signal comes out of the rack,
/// after the latency it states has been made up for.
fn offset(m: Module, bpm: u32) -> i64 {
    let p = patch(vec![m]);
    let mut x = vec![0f32; 48000 * 8];
    x[60000..60002].copy_from_slice(&[0.5, -0.25]);
    let mut rack = Rack::new(&p, bpm).unwrap();
    for (i, b) in x.chunks_mut(512).enumerate() {
        rack.process(b, i as u64 * 256);
    }
    let at = x.iter().position(|v| *v != 0.).unwrap();
    assert_eq!(x[at..at + 2], [0.5, -0.25], "exact, and on both sides");
    assert_eq!(x.iter().filter(|v| **v != 0.).count(), 2);
    (at / 2) as i64 - 30000 - p.latency() as i64
}

#[test]
fn a_track_moves_by_exactly_the_time_that_was_asked() {
    assert_eq!(offset(nudge(&[]), 120), 0);
    assert_eq!(offset(nudge(&[("Time", 12.5)]), 120), 600);
    assert_eq!(offset(nudge(&[("Time", -12.5)]), 120), -600);
    let samples = [("Move by", 1.), ("Samples", -37.)];
    assert_eq!(offset(nudge(&samples), 120), -37);
    let off = [("Move by", 1.), ("Samples", 1.), ("Look-ahead", 0.)];
    assert_eq!(nudge(&off).latency(), 0);
    assert_eq!(offset(nudge(&off), 120), 1);
    let beats = [("Move by", 2.), ("Beats", -0.25), ("Look-ahead", 6.)];
    assert_eq!(offset(nudge(&beats), 120), -6000);
    assert_eq!(offset(nudge(&beats), 90), -8000);
    // Never earlier than the look-ahead reaches, and the page says so.
    let far = nudge(&[("Time", -400.)]);
    assert_eq!(offset(far.clone(), 120), -4800);
    assert_eq!(place::wanted(&far.params, 120., Rate::FILE), -19200);
    assert_eq!(place::moved(&far.params, 120., Rate::FILE), -4800);
}

#[test]
fn one_side_can_move_alone_and_moves_do_not_click() {
    let p = patch(vec![nudge(&[
        ("Move by", 1.),
        ("Samples", 5.),
        ("Side", 2.),
        ("Look-ahead", 0.),
    ])]);
    let x = noise(1000);
    let y = render(&p, &x);
    for i in 10..1000 {
        assert_eq!([y[i * 2], y[i * 2 + 1]], [x[i * 2], x[(i - 5) * 2 + 1]]);
    }
    let x = sine(200., 0.5, 48000);
    let mut rack = Rack::new(&patch(vec![nudge(&[])]), 120).unwrap();
    let mut y = x.clone();
    for (i, b) in y.chunks_mut(512).enumerate() {
        if i > 40 && i % 7 == 0 {
            rack.set(0, 1, ((i * 37) % 200) as f32 - 90.);
        }
        rack.process(b, i as u64 * 256);
    }
    let left: Vec<f32> = y.iter().step_by(2).skip(6000).copied().collect();
    let jump = left.windows(2).map(|w| (w[0] - w[1]).abs());
    // A tone of this level moves by 0.013 in a frame.
    assert!(jump.fold(0f32, f32::max) < 0.016);
}

#[test]
fn both_sides_go_where_they_are_put() {
    let x = noise(4000);
    let run = |set: &[(&str, f32)]| render(&patch(vec![named(Kind::Places, set)]), &x);
    assert_eq!(run(&[]), x, "nothing changes at rest");
    let y = run(&[("Left to", 1.), ("Right to", -1.)]);
    assert!(y.chunks(2).zip(x.chunks(2)).all(|(y, x)| y == [x[1], x[0]]));
    for (law, level) in [(0., 0.5f32.sqrt()), (1., 0.5), (2., 1.)] {
        let y = run(&[("Left to", 0.), ("Right to", 0.), ("Centre", law)]);
        for (y, x) in y.chunks(2).zip(x.chunks(2)).skip(1) {
            let want = (x[0] + x[1]) * level;
            assert!((y[0] - want).abs() < 1e-5 && (y[1] - want).abs() < 1e-5);
        }
    }
    let y = run(&[("Mid to side", -1.)]);
    assert!(y.chunks(2).all(|f| (f[0] - f[1]).abs() < 1e-6));
    let y = run(&[("Mid to side", 1.)]);
    assert!(y.chunks(2).all(|f| (f[0] + f[1]).abs() < 1e-6));
    let y = run(&[("Width", 0.)]);
    assert!(y.chunks(2).all(|f| (f[0] - f[1]).abs() < 1e-6));
    // Mono at the bottom, untouched above.
    let p = patch(vec![named(Kind::Places, &[("Mono below", 200.)])]);
    let side = |hz: f32| {
        let mut x = sine(hz, 0.5, 48000);
        x.iter_mut().skip(1).step_by(2).for_each(|v| *v = -*v);
        db(rms(&render(&p, &x)[48000..]) / rms(&x[48000..]))
    };
    assert!(side(40.) < -26. && side(4000.).abs() < 0.05);
}
