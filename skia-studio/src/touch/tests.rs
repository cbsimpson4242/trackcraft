// SPDX-License-Identifier: GPL-3.0-or-later
//! Every gesture at its thresholds, from lists of contacts and without any
//! device. Places in the lists are millimetres and are played at two very
//! different densities.
use super::{
    feed::{self, Fed},
    gestures::*,
    inertia::Fling,
    pen::{lean, velocity, Feel},
    replay, *,
};
use sdl2::{
    event::Event,
    mouse::{MouseButton, MouseState, MouseWheelDirection},
};
use std::time::Duration;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn densities() -> [Density; 2] {
    [Density::of(96., 1.), Density::of(264., 1.25)]
}
const USE: Claim = Claim::Surface(1, One::Use(Duration::from_millis(90)));
const AT_ONCE: Claim = Claim::Surface(1, One::Use(Duration::ZERO));
const LIST: Claim = Claim::Surface(2, One::Scroll);

/// Play a list at a density, with places in millimetres, then let time pass up
/// to `end`. What comes out has its places in millimetres again.
fn play(d: Density, claim: Claim, text: &str, end: u64) -> Vec<Gesture> {
    let mut g = Gestures::on(d);
    run(&mut g, d, |_| claim, text, end)
}
fn run(
    g: &mut Gestures,
    d: Density,
    claim: impl Fn(&Contact) -> Claim,
    text: &str,
    end: u64,
) -> Vec<Gesture> {
    let one = d.mm(1.);
    let mut out = vec![];
    for mut c in replay::list(text) {
        (c.x, c.y) = (c.x * one, c.y * one);
        // Pictures are drawn in between.
        out.extend(g.tick(c.at.saturating_sub(ms(1))));
        out.extend(g.feed(c, &claim));
    }
    out.extend(g.tick(ms(end)));
    out
}
/// The names of what came, without repeating movements.
fn names(all: &[Gesture]) -> Vec<String> {
    let mut out: Vec<String> = all
        .iter()
        .map(|g| match g {
            Gesture::Tap { count, .. } => format!("tap {count}"),
            g => {
                let text = format!("{g:?}").to_lowercase();
                text.split([' ', '(', '{']).next().unwrap().into()
            }
        })
        .collect();
    out.dedup();
    out
}

#[test]
fn a_tap_turns_into_a_drag_at_the_same_way_on_every_display() {
    for d in densities() {
        // The same way in millimetres, whatever it is in dots.
        let near = "0 down finger 1 50 50\n150 move finger 1 52 50\n200 up finger 1 52 50";
        assert_eq!(names(&play(d, USE, near, 300)), ["tap 1"], "{d:?}");
        let far = "0 down finger 1 50 50\n150 move finger 1 52.4 50\n200 up finger 1 52.4 50";
        assert_eq!(names(&play(d, USE, far, 300)), ["begin", "end"], "{d:?}");
        // A pen is steadier.
        let pen = far.replace("finger", "pen").replace("52.4", "50.8");
        assert_eq!(names(&play(d, USE, &pen, 300)), ["begin", "end"]);
        let pen = pen.replace("50.8", "50.4");
        assert_eq!(names(&play(d, USE, &pen, 300)), ["tap 1"]);
    }
    let same = "0 down finger 1 50 50\n150 move finger 1 58 50\n200 up finger 1 58 50";
    // Eight dots are a drag on a coarse display and nothing on a fine one.
    let dots = |d: Density| {
        let mut g = Gestures::on(d);
        let all: Vec<_> = replay::list(same)
            .into_iter()
            .flat_map(|c| g.feed(c, |_| AT_ONCE))
            .collect();
        names(&all)
    };
    assert_eq!(dots(Density::of(60., 1.)), ["begin", "end"]);
    assert_eq!(dots(Density::of(264., 1.)), ["tap 1"]);
}
#[test]
fn two_taps_are_one_double_tap_if_they_are_near_and_soon() {
    let two = |gap: u64, mm: f32| {
        let (a, b) = (60 + gap, 120 + gap);
        let x = 50. + mm;
        format!(
            "0 down finger 1 50 50\n60 up finger 1 50 50\n\
             {a} down finger 2 {x} 50\n{b} up finger 2 {x} 50"
        )
    };
    for d in densities() {
        let count = |t: String| names(&play(d, USE, &t, 900));
        assert_eq!(count(two(330, 6.9)), ["tap 1", "tap 2"]);
        assert_eq!(count(two(331, 0.)), ["tap 1"], "both are first ones");
        assert_eq!(count(two(100, 7.1)), ["tap 1"]);
        // A third one begins again.
        let three = two(100, 0.) + "\n400 down finger 3 50 50\n440 up finger 3 50 50";
        assert_eq!(count(three), ["tap 1", "tap 2", "tap 1"]);
    }
}
#[test]
fn a_finger_that_rests_presses_and_one_that_moves_drags() {
    for d in densities() {
        let rest = "0 down finger 1 50 50\n200 move finger 1 51 51";
        assert!(play(d, USE, rest, 479).is_empty());
        assert_eq!(names(&play(d, USE, rest, 480)), ["long"]);
        let slide = "0 down finger 1 50 50\n600 move finger 1 60 50\n700 up finger 1 60 50";
        assert_eq!(
            names(&play(d, USE, slide, 900)),
            ["long", "slide", "settle"]
        );
        let moves = "0 down finger 1 50 50\n479 move finger 1 53 50";
        assert_eq!(names(&play(d, USE, moves, 900)), ["begin"]);
        let mut g = Gestures::on(d);
        g.feed(replay::list("20 down finger 1 9 9")[0], |_| USE);
        assert_eq!(g.due(), Some(ms(20) + LONG));
    }
}
#[test]
fn the_pointer_waits_for_a_second_finger_and_the_pencil_does_not() {
    let early = "0 down finger 1 50 50\n30 move finger 1 55 50\n60 move finger 1 57 50";
    for d in densities() {
        assert!(play(d, USE, early, 89).is_empty());
        let all = play(d, USE, early, 90);
        assert_eq!(names(&all), ["begin"]);
        // It begins where the finger came down and goes on to where it is.
        let Gesture::Begin { from, now } = all[0] else {
            panic!()
        };
        assert!((from.x - d.mm(50.)).abs() < 0.01 && (now.x - d.mm(57.)).abs() < 0.01);
        assert_eq!(
            names(&play(d, AT_ONCE, early, 60)),
            ["begin", "draw"],
            "drawing tools begin with the movement"
        );
    }
}
#[test]
fn a_second_finger_soon_after_takes_a_stroke_back() {
    let with = |at: u64| {
        let end = at + 40;
        format!(
            "0 down finger 1 50 50\n30 move finger 1 55 50\n\
             {at} down finger 2 80 50\n{end} move finger 2 84 50"
        )
    };
    for d in densities() {
        let all = play(d, AT_ONCE, &with(30 + 179), 400);
        assert_eq!(names(&all), ["begin", "undo", "grasp", "pan"]);
        // Later the hand is at work and the other finger means nothing.
        let all = play(d, AT_ONCE, &with(30 + 180), 400);
        assert_eq!(names(&all), ["begin"]);
    }
}
fn last_pan(all: &[Gesture]) -> Pinch {
    let pans = all.iter().rev().find_map(|g| match g {
        Gesture::Pan { pinch, .. } => Some(*pinch),
        _ => None,
    });
    pans.expect("a pan")
}
#[test]
fn two_fingers_pan_and_only_zoom_once_they_mean_it() {
    for d in densities() {
        let mm = d.mm(1.);
        // Side by side to the right, and a little closer: no zoom.
        let pan = "0 down finger 1 40 50\n10 down finger 2 70 50\n\
                   40 move finger 1 41 50\n40 move finger 2 71 50\n\
                   50 move finger 1 50 50\n50 move finger 2 77.6 50";
        let p = last_pan(&play(d, USE, pan, 60));
        assert_eq!((p.wider, p.higher), (1., 1.));
        assert!((p.to.0 - p.from.0 - 8.8 * mm).abs() < 0.01 * mm, "{p:?}");
        // Farther apart in time only.
        let wide = "0 down finger 1 40 50\n10 down finger 2 70 50\n\
                    50 move finger 2 72.6 50\n60 move finger 1 24.3 50\n70 move finger 2 88.3 50";
        let p = last_pan(&play(d, USE, wide, 80));
        assert!((p.wider - 64. / 32.6).abs() < 0.01, "{p:?}");
        assert_eq!(p.higher, 1., "their height says nothing");
        assert!((p.to.0 - 56.3 * mm).abs() < 0.01 * mm);
        // Both ways at once, each by its own share.
        let both = "0 down finger 1 40 40\n10 down finger 2 60 60\n\
                    50 move finger 2 62 62\n60 move finger 1 20 40\n70 move finger 2 64 73";
        let p = last_pan(&play(d, USE, both, 80));
        assert!((p.wider - 44. / 22.).abs() < 0.01, "{p:?}");
        assert!((p.higher - 33. / 22.).abs() < 0.01, "{p:?}");
    }
}
#[test]
fn two_fingers_on_different_things_have_nothing_to_do_with_each_other() {
    let d = densities()[0];
    let two = "0 down finger 1 40 50\n10 down finger 2 70 50\n\
               150 move finger 1 48 50\n150 move finger 2 77 50\n\
               300 up finger 1 48 50\n310 up finger 2 77 50";
    let claim = |c: &Contact| match c.id.1 {
        1 => Claim::Surface(7, One::Use(Duration::ZERO)),
        _ => Claim::Control,
    };
    let mut g = Gestures::on(d);
    let all = run(&mut g, d, claim, two, 400);
    let held = |g: &&Gesture| matches!(g, Gesture::Hold(c) if c.id.1 == 2);
    assert_eq!(all.iter().filter(held).count(), 3, "every movement");
    let own = all.iter().filter(|g| !held(g)).copied().collect::<Vec<_>>();
    assert_eq!(names(&own), ["begin", "end"]);
    assert_eq!(g.count(), 0);
}
#[test]
fn a_flick_scrolls_a_list_and_a_rest_before_lifting_stops_it() {
    let speed = |all: &[Gesture]| {
        let drop = all.iter().find_map(|g| match g {
            Gesture::Drop { speed, .. } => Some(*speed),
            _ => None,
        });
        drop.expect("let go")
    };
    for d in densities() {
        let flick = "0 down finger 1 50 50\n20 move finger 1 50 45\n40 move finger 1 50 38\n\
                     60 move finger 1 50 30\n70 up finger 1 50 30";
        let all = play(d, LIST, flick, 80);
        assert_eq!(names(&all), ["grasp", "pan", "drop"]);
        let v = speed(&all);
        assert!(v.0 == 0. && (v.1 / d.mm(1.) + 20. / 0.07).abs() < 1., "{v:?}");
        let rest = flick.replace("70 up", "400 up");
        assert_eq!(speed(&play(d, LIST, &rest, 500)), (0., 0.));
        let slow = "0 down finger 1 50 50\n40 move finger 1 50 45\n200 up finger 1 50 45";
        let v = speed(&play(d, LIST, slow, 210));
        assert!(Fling::new(v, FLICK, d, ms(210)).is_none());
    }
}
#[test]
fn a_quick_flick_moves_the_view_where_the_pointer_would_select() {
    let d = densities()[1];
    let flick = "0 down finger 1 50 50\n30 move finger 1 40 50\n60 up finger 1 26 50";
    assert_eq!(names(&play(d, USE, flick, 70)), ["grasp", "pan", "drop"]);
    // With a pencil the same movement is a stroke.
    assert_eq!(
        names(&play(d, AT_ONCE, flick, 70)),
        ["begin", "draw", "end"]
    );
}
#[test]
fn inertia_fades_ends_and_does_not_depend_on_the_pictures() {
    for d in densities() {
        let mm = d.mm(1.);
        assert!(Fling::new((54. * mm, 0.), FLICK, d, ms(0)).is_none());
        let go = |step: u64| {
            let mut f = Fling::new((300. * mm, -120. * mm), FLICK, d, ms(1000)).unwrap();
            let (mut to, mut t, mut last) = ((0., 0.), 1000, f32::MAX);
            while let Some((dx, dy)) = f.step(ms(t)) {
                to = (to.0 + dx / mm, to.1 + dy / mm);
                assert!(dx <= last + 1e-3, "it only gets slower");
                last = if t == 1000 { f32::MAX } else { dx };
                t += step;
                assert!(t < 5000, "it never ends");
            }
            to
        };
        let (a, b) = (go(4), go(37));
        assert!((a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 0.1);
        // Nearly the whole way that such a speed has in it.
        assert!((85. ..98.).contains(&a.0), "{a:?}");
        assert!((a.1 / a.0 + 0.4).abs() < 0.01, "in the same direction");
        // No hand is faster than this.
        let wild = Fling::new((1e9, 0.), FLICK, d, ms(0)).unwrap();
        let mut wild = wild;
        assert!(wild.step(ms(9000)).unwrap().0 / mm < 900.);
    }
}
#[test]
fn a_hand_beside_a_pen_counts_for_nothing() {
    let d = densities()[0];
    let claim = |c: &Contact| match c.x > d.mm(200.) {
        true => Claim::Aside,
        false => USE,
    };
    let go = |text: &str| {
        let mut g = Gestures::on(d);
        names(&run(&mut g, d, claim, text, 5000))
    };
    // The pen hovers, then the palm comes down and moves.
    let palm = "0 hover pen 1 50 50 0\n50 down finger 1 70 80\n90 move finger 1 80 80\n\
                700 up finger 1 80 80";
    assert_eq!(go(palm), ["hover"]);
    // The hand came first and had begun something.
    let first = "0 down finger 1 70 80\n100 move finger 1 80 80\n140 hover pen 1 50 50 0\n\
                 200 move finger 1 90 80\n300 up finger 1 90 80";
    assert_eq!(go(first), ["begin", "undo", "hover"]);
    // 600 ms after it was last seen fingers work again.
    let gone = |t: u64| {
        let up = t + 50;
        format!("0 hover pen 1 50 50 0\n100 away pen 1 50 50\n{t} down finger 1 70 80\n{up} up finger 1 70 80")
    };
    assert_eq!(go(&gone(699)), ["hover"]);
    assert_eq!(go(&gone(700)), ["hover", "tap 1"]);
    // Keys for the other hand work all the time, away from the pen.
    let other = "0 hover pen 1 50 50 0\n50 down finger 1 230 80\n90 up finger 1 230 80";
    assert_eq!(go(other), ["hover", "hold"]);
    let close = "0 hover pen 1 180 50 0\n50 down finger 1 230 60\n90 up finger 1 230 60";
    assert_eq!(go(close), ["hover"]);
}
#[test]
fn a_lost_end_and_a_lost_window_leave_nothing_behind() {
    let d = densities()[0];
    let mut g = Gestures::on(d);
    let text = "0 down finger 1 50 50\n100 move finger 1 60 50\n200 down finger 1 20 20";
    let all = run(&mut g, d, |_| USE, text, 210);
    assert_eq!(names(&all), ["begin", "undo"]);
    assert_eq!(g.count(), 1);
    run(&mut g, d, |_| Claim::Control, "250 down finger 2 90 90", 260);
    assert_eq!(names(&g.clear()), ["hold"]);
    assert_eq!(g.count(), 0);
    let two = "300 down finger 1 40 50\n310 down finger 2 70 50\n330 cancel finger 1 40 50";
    let all = run(&mut g, d, |_| USE, two, 340);
    assert!(matches!(all.last(), Some(Gesture::Drop { speed, .. }) if *speed == (0., 0.)));
}
#[test]
fn the_same_list_always_gives_the_same_gestures() {
    let text = "0 down finger 1 40 50\n10 down finger 2 70 50 0.4\n30 move finger 1 30 44\n\
                60 up finger 2 70 50\n90 down finger 3 80 50\n120 move finger 3 95 50\n\
                130 up finger 1 30 44\n140 up finger 3 99 50";
    for d in densities() {
        assert_eq!(play(d, USE, text, 200), play(d, USE, text, 200));
    }
}
#[test]
fn density_follows_the_display_and_doubts_nonsense() {
    let mm = |dpi, dots| Density::of(dpi, dots).mm(25.4);
    assert_eq!(mm(96., 1.), 96.);
    assert_eq!(mm(192., 2.), 96.);
    assert_eq!(mm(264., 1.), 264.);
    for odd in [0., 12., 5000., f32::NAN, f32::INFINITY, -96.] {
        assert_eq!(mm(odd, 1.), 96., "{odd}");
    }
    assert!(mm(96., 0.).is_finite());
}
#[test]
fn pens_map_pressure_and_lean() {
    for feel in [Feel::Soft, Feel::Even, Feel::Firm] {
        assert_eq!((velocity(feel, 0.), velocity(feel, 1.)), (1, 127));
        let all: Vec<u8> = (0..=50).map(|k| velocity(feel, k as f32 / 50.)).collect();
        assert!(all.windows(2).all(|w| w[0] <= w[1]));
    }
    let half = |f| velocity(f, 0.5);
    assert!(half(Feel::Soft) > half(Feel::Even) && half(Feel::Even) > half(Feel::Firm));
    assert_eq!(lean((0., 0.)), 0.);
    assert_eq!(lean((60., 0.)), 1.);
    assert!((lean((0., -30.)) - 0.5).abs() < 1e-6);
}

// ---------------------------------------------------------- the event loop

fn finger(kind: Phase, (x, y): (f32, f32), pressure: f32) -> Event {
    let (timestamp, touch_id, finger_id, dx, dy) = (1234, 5, 6, 0., 0.);
    match kind {
        Phase::Down => Event::FingerDown {
            timestamp,
            touch_id,
            finger_id,
            x,
            y,
            dx,
            dy,
            pressure,
        },
        Phase::Up => Event::FingerUp {
            timestamp,
            touch_id,
            finger_id,
            x,
            y,
            dx,
            dy,
            pressure,
        },
        _ => Event::FingerMotion {
            timestamp,
            touch_id,
            finger_id,
            x,
            y,
            dx,
            dy,
            pressure,
        },
    }
}
#[test]
fn fingers_of_the_window_become_contacts_in_units_of_the_interface() {
    let size = (1440., 900.);
    for phase in [Phase::Down, Phase::Move, Phase::Up] {
        let fed = feed::read(&finger(phase, (0.25, 0.5), 1.), size, |_| true);
        let Fed::Contact(c) = fed else {
            panic!("{fed:?}")
        };
        assert_eq!((c.phase, c.x, c.y), (phase, 360., 450.));
        assert_eq!((c.id, c.at), (Id(5, 6), ms(1234)));
        assert_eq!(c.pressure, None, "1 is what is said without a sensor");
    }
    let fed = feed::read(&finger(Phase::Down, (0., 0.), 0.3), size, |_| true);
    assert!(matches!(fed, Fed::Contact(c) if c.pressure == Some(0.3)));
    // A pad beside the screen moves the pointer by itself.
    let pad = feed::read(&finger(Phase::Down, (0.5, 0.5), 1.), size, |_| false);
    assert_eq!(pad, Fed::Nothing);
    let odd = feed::read(&finger(Phase::Down, (f32::NAN, 0.5), 1.), size, |_| true);
    assert_eq!(odd, Fed::Nothing);
}
#[test]
fn a_mouse_made_out_of_a_finger_is_dropped_and_a_real_one_is_not() {
    let mouse = |which: u32| {
        let (timestamp, window_id, x, y) = (0, 1, 10, 10);
        [
            Event::MouseButtonDown {
                timestamp,
                window_id,
                which,
                mouse_btn: MouseButton::Left,
                clicks: 1,
                x,
                y,
            },
            Event::MouseMotion {
                timestamp,
                window_id,
                which,
                mousestate: MouseState::from_sdl_state(0),
                x,
                y,
                xrel: 0,
                yrel: 0,
            },
            Event::MouseButtonUp {
                timestamp,
                window_id,
                which,
                mouse_btn: MouseButton::Left,
                clicks: 1,
                x,
                y,
            },
            Event::MouseWheel {
                timestamp,
                window_id,
                which,
                x: 0,
                y: 1,
                direction: MouseWheelDirection::Normal,
                precise_x: 0.,
                precise_y: 1.,
                mouse_x: 10,
                mouse_y: 10,
            },
        ]
    };
    for e in mouse(u32::MAX) {
        assert_eq!(feed::read(&e, (100., 100.), |_| true), Fed::Nothing);
    }
    for e in mouse(0).into_iter().chain(mouse(3)) {
        assert_eq!(feed::read(&e, (100., 100.), |_| true), Fed::Other);
    }
    // Two fingers are told by their contacts on a screen, and as one event by
    // a pad, which still zooms as it always did.
    let two = Event::MultiGesture {
        timestamp: 0,
        touch_id: 5,
        d_theta: 0.,
        d_dist: 0.1,
        x: 0.5,
        y: 0.5,
        num_fingers: 2,
    };
    assert_eq!(feed::read(&two, (100., 100.), |_| true), Fed::Nothing);
    assert_eq!(feed::read(&two, (100., 100.), |_| false), Fed::Other);
}
#[test]
fn recorded_lines_are_read_and_wrong_ones_are_named() {
    let c = replay::line("900 hover pen 1 500 320 0.25 12 -30 barrel # over a clip")
        .unwrap()
        .unwrap();
    assert_eq!((c.at, c.phase, c.kind), (ms(900), Phase::Hover, Kind::Pen));
    assert_eq!((c.x, c.y, c.pressure), (500., 320., Some(0.25)));
    assert_eq!((c.tilt, c.barrel), (Some((12., -30.)), true));
    assert!(replay::line("  # nothing").unwrap().is_none());
    for (text, what) in [
        ("5 fall finger 1 2 3", "fall"),
        ("5 down thumb 1 2 3", "thumb"),
        ("5 down finger 1 2", "y is missing"),
    ] {
        let e = format!("{:#}", replay::line(text).unwrap_err());
        assert!(e.contains(what), "{e}");
    }
}
