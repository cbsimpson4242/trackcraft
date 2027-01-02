// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers on the drawn interface, at 96 dots in an inch: contacts go in where
//! the window hands them over, and the project shows what they did.
use super::*;
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        simulated::Output,
    },
    touch::replay,
};
use super::super::shell_tests::{at, find, middle, see, steps, wide};

/// Play recorded contacts, with pictures in between as the window has them.
pub fn hand(a: &mut Studio, text: &str) -> Result<()> {
    for c in replay::list(text) {
        a.touch_tick(c.at)?;
        a.touch(c)?;
    }
    Ok(())
}
/// A finger that comes down somewhere and lifts there.
pub fn tap(a: &mut Studio, ms: u64, (x, y): (f32, f32)) -> Result<()> {
    let up = ms + 40;
    hand(
        a,
        &format!("{ms} down finger 1 {x} {y}\n{up} up finger 1 {x} {y}"),
    )
}
type Place = (f32, f32);
/// Several fingers that go from one place to another in the same steps.
pub fn slide(
    a: &mut Studio,
    ms: u64,
    each: u64,
    ways: &[(Place, Place)],
) -> Result<()> {
    let line = |what: &str, t: u64, n: usize, (x, y): (f32, f32)| {
        format!("{t} {what} finger {} {x} {y}\n", n + 1)
    };
    let mut text = String::new();
    for (n, w) in ways.iter().enumerate() {
        text += &line("down", ms + n as u64, n, w.0);
    }
    for k in 1..=5 {
        for (n, (from, to)) in ways.iter().enumerate() {
            let share = k as f32 / 5.;
            let p = (
                from.0 + (to.0 - from.0) * share,
                from.1 + (to.1 - from.1) * share,
            );
            text += &line("move", ms + k * each + n as u64, n, p);
        }
    }
    for (n, w) in ways.iter().enumerate() {
        text += &line("up", ms + 6 * each + 100 + n as u64, n, w.1);
    }
    hand(a, &text)
}
/// The mixer in the whole window.
fn mixer(n: usize) -> Result<Studio> {
    let mut a = wide(n)?;
    see(&mut a);
    a.action(Action::Tab(Tab::Mixer))?;
    see(&mut a);
    Ok(a)
}
fn level(a: &Studio, i: usize) -> f64 {
    a.now.session.tracks[i].lane.volume
}

#[test]
fn a_tap_clicks_once_and_a_finger_that_leaves_does_nothing() -> Result<()> {
    let mut a = mixer(3)?;
    a.prefs.set.glass = false;
    let on = |a: &Studio| a.now.session.tracks[1].lane.solo;
    let p = middle(find(&a, Solo(1)));
    tap(&mut a, 0, p)?;
    assert!(on(&a));
    tap(&mut a, 1000, p)?;
    assert!(!on(&a));
    // Down on it and lifted elsewhere.
    slide(&mut a, 2000, 20, &[(p, (p.0 + 200., p.1 - 90.))])?;
    assert!(!on(&a));
    // Slid a little, and still on it.
    slide(&mut a, 3000, 20, &[((p.0 - 9., p.1), (p.0 + 8., p.1))])?;
    assert!(on(&a));
    assert!(!a.touch.active() && !a.touch.busy());
    Ok(())
}
#[test]
fn a_finger_beside_a_small_control_means_it_and_a_pen_does_not() -> Result<()> {
    let mut a = wide(3)?;
    a.prefs.set.glass = false;
    see(&mut a);
    let solo = |a: &Studio| a.now.session.tracks[0].lane.solo;
    let h = find(&a, Solo(0));
    // Above it, where only the row is.
    let above = (h.x + h.w / 2., h.y - 4.);
    assert!(!matches!(a.hit(above.0, above.1), Some(x) if x.action == Solo(0)));
    let (x, y) = above;
    hand(&mut a, &format!("0 down pen 1 {x} {y}\n30 up pen 1 {x} {y}"))?;
    assert!(!solo(&a));
    tap(&mut a, 2000, above)?;
    assert!(solo(&a));
    // Another control that is directly below wins.
    let m = find(&a, Mute(0));
    tap(&mut a, 3000, (m.x + m.w - 1., m.y + m.h / 2.))?;
    assert!(a.now.session.tracks[0].lane.mute && solo(&a));
    Ok(())
}
#[test]
fn two_fingers_hold_two_faders_in_one_step() -> Result<()> {
    let mut a = mixer(4)?;
    let (p, q) = (middle(find(&a, Volume(0))), middle(find(&a, Volume(2))));
    let way = find(&a, Volume(0)).h - 24.;
    let was = (level(&a, 0), level(&a, 2));
    let other = level(&a, 1);
    let from = steps(&a);
    slide(
        &mut a,
        0,
        20,
        &[(p, (p.0, p.1 - 40.)), (q, (q.0, q.1 + 30.))],
    )?;
    // The first 0.7 mm settle the finger.
    let all = way.max(90.7);
    let (up, down) = ((40. - 2.65) / all, (30. - 2.65) / all);
    let gain = |v: f64| auto::info(&a.now.session, Owner::Track(0), &Param::Volume).unwrap().scale.norm(v);
    assert!((gain(level(&a, 0)) - gain(was.0) - up).abs() < 0.02, "{}", level(&a, 0));
    assert!((gain(was.1) - gain(level(&a, 2)) - down).abs() < 0.02);
    assert_eq!(level(&a, 1), other);
    assert_eq!(steps(&a), from + 1, "one step to undo");
    a.action(Undo)?;
    assert_eq!((level(&a, 0), level(&a, 2)), was);
    // The next gesture has a step of its own.
    slide(&mut a, 3000, 20, &[(p, (p.0, p.1 - 40.))])?;
    slide(&mut a, 6000, 20, &[(p, (p.0, p.1 - 40.))])?;
    assert_eq!(steps(&a), from + 2);
    Ok(())
}
#[test]
fn a_fader_gets_finer_beside_it_and_with_another_finger_and_rests_after_two_taps() -> Result<()> {
    let mut a = mixer(3)?;
    let p = middle(find(&a, Volume(1)));
    let go = |a: &mut Studio, text: String| -> Result<f64> {
        a.now.session.tracks[1].lane.volume = 0.5;
        hand(a, &text)?;
        Ok(level(a, 1) - 0.5)
    };
    let (x, y) = p;
    let way = |t: u64, x: f32| {
        let (b, c, d) = (t + 20, t + 40, t + 60);
        let to = y - 40.;
        format!(
            "{t} down finger 1 {} {y}\n{b} move finger 1 {x} {y}\n\
             {c} move finger 1 {x} {to}\n{d} up finger 1 {x} {to}\n",
            p.0 - 5.
        )
    };
    let whole = go(&mut a, way(0, x))?;
    let near = go(&mut a, way(2000, x + 40.))?;
    let far = go(&mut a, way(4000, x + 200.))?;
    assert!((whole - near).abs() < 1e-9, "a little beside is the same");
    assert!(far > 0. && far < whole / 3., "{far} of {whole}");
    let farther = go(&mut a, way(6000, x + 400.))?;
    assert!(farther > 0. && farther < far * 0.6);
    let text = format!(
        "8000 down finger 1 {x} {y}\n8010 down finger 2 {x} {}\n8020 move finger 1 {x} {}\n\
         8040 move finger 1 {x} {}\n8060 up finger 1 {x} {}\n8080 up finger 2 {x} {y}",
        y + 9.,
        y - 5.,
        y - 45.,
        y - 45.
    );
    let fine = go(&mut a, text)?;
    assert!((fine / (whole * 0.15) - 1.).abs() < 0.2, "{fine} of {whole}");
    // Two taps, and no more than two.
    a.now.session.tracks[1].lane.volume = 0.5;
    tap(&mut a, 10_000, p)?;
    assert_eq!(level(&a, 1), 0.5);
    tap(&mut a, 10_200, p)?;
    assert!((level(&a, 1) - 1.).abs() < 1e-6);
    Ok(())
}

/// Plays through a device that exists only here, whose time and that of the
/// fingers are the same.
struct Stage {
    a: Studio,
    began: Instant,
    played: u64,
}
const BLOCK: u64 = 480;
impl Stage {
    fn new(mut a: Studio) -> Result<Self> {
        a.looping = false;
        a.live.desk = Some(vec![]);
        let began = Instant::now();
        a.live.moment = Some(began);
        a.start_playing()?;
        Ok(Self {
            a,
            began,
            played: 0,
        })
    }
    fn out(&mut self) -> &mut Output {
        self.a.live.desk.as_mut().unwrap().last_mut().unwrap()
    }
    /// Contacts whose times are ms from the first callback on. The editor is
    /// refreshed after each block, and hears of fingers a little late.
    fn hand(&mut self, text: &str) -> Result<()> {
        for c in replay::list(text) {
            let ms = |t: Duration| t.as_millis() as u64;
            while self.played / 48 < ms(c.at) + 5 {
                let at = self.began + Duration::from_millis(self.played / 48);
                self.out().play(BLOCK as usize, at);
                self.played += BLOCK;
                self.a.live.moment = Some(at);
                self.a.tick()?;
            }
            let late = c.at + Duration::from_millis(3);
            self.a.touch_tick(late)?;
            self.a.live.moment = Some(self.began + late);
            self.a.touch(c)?;
        }
        // What came last is heard as well.
        for _ in 0..12 {
            let at = self.began + Duration::from_millis(self.played / 48);
            self.out().play(BLOCK as usize, at);
            self.played += BLOCK;
            self.a.live.moment = Some(at);
            self.a.tick()?;
        }
        Ok(())
    }
}
#[test]
fn five_faders_are_written_at_the_frames_where_the_fingers_moved() -> Result<()> {
    let mut a = mixer(6)?;
    a.envelope.mode = 1;
    let faders: Vec<_> = (0..5).map(|i| middle(find(&a, Volume(i)))).collect();
    let steps_before = steps(&a);
    let levels: Vec<_> = (0..5).map(|i| level(&a, i)).collect();
    let mut s = Stage::new(a)?;
    let mut text = String::new();
    // Each finger settles with its first movement, and then leaps at a time of
    // its own that lies within a block.
    for (n, (x, y)) in faders.iter().enumerate() {
        let k = n + 1;
        text += &format!("{} down finger {k} {x} {y}\n", 100 + n);
    }
    for (n, (x, y)) in faders.iter().enumerate() {
        let k = n + 1;
        text += &format!("{} move finger {k} {x} {}\n", 150 + n, y + 4.);
    }
    for (n, (x, y)) in faders.iter().enumerate() {
        let (k, t) = (n + 1, 203 + 13 * n);
        text += &format!("{t} move finger {k} {x} {}\n", y + 14.);
    }
    for (n, (x, y)) in faders.iter().enumerate() {
        let (k, t) = (n + 1, 303 + 13 * n);
        text += &format!("{t} move finger {k} {x} {}\n", y + 24. + n as f32);
    }
    for (n, (x, y)) in faders.iter().enumerate() {
        text += &format!("{} up finger {} {x} {}\n", 420 + n, n + 1, y + 24. + n as f32);
    }
    s.hand(&text)?;
    let a = &mut s.a;
    for n in 0..5 {
        let points = auto::points(&a.now.session, Owner::Track(n), &Param::Volume);
        let points = points.unwrap_or_else(|| panic!("fader {n} was not written"));
        let at = |ms: usize| (ms * 48) as u64;
        let v = |ms: usize| auto::value(&points, at(ms)).unwrap();
        // It leaves the value that it had, with the ramp that every one has
        // before it.
        assert!(points.iter().any(|p| p.at == at(203 + 13 * n)), "{points:?}");
        assert!((v(200 + 13 * n) - v(160)).abs() < 0.03, "fader {n}: {points:?}");
        assert!(v(203 + 13 * n) < v(200 + 13 * n) - 0.05);
        // It stands until the second movement, and has its own value then.
        assert!((v(210 + 13 * n) - v(300 + 13 * n)).abs() < 0.005);
        assert!(points.iter().any(|p| p.at == at(303 + 13 * n)), "{points:?}");
        assert!(v(303 + 13 * n) < v(300 + 13 * n) - 0.05);
    }
    assert!(auto::points(&a.now.session, Owner::Track(5), &Param::Volume).is_none());
    a.finish_write();
    assert_eq!(steps(a), steps_before + 1, "one step to undo");
    assert!((0..5).all(|i| level(a, i) == levels[i]), "faders stay where they were");
    Ok(())
}
#[test]
fn a_pinch_keeps_what_is_between_the_fingers_there() -> Result<()> {
    let mut a = wide(20)?;
    see(&mut a);
    (a.start, a.span) = (96_000, 192_000);
    see(&mut a);
    let h = a.field().unwrap();
    let under = |a: &Studio, x: f32| {
        a.start as f64 + ((x - h.x) / h.w) as f64 * a.span as f64
    };
    let (x, y) = (h.x + h.w * 0.4, h.y + 100.);
    let mid = under(&a, x);
    let zoom = a.arrange.zoom;
    slide(
        &mut a,
        0,
        16,
        &[((x - 90., y), (x - 180., y)), ((x + 90., y), (x + 180., y))],
    )?;
    assert!((under(&a, x) - mid).abs() < 2., "{} {mid}", under(&a, x));
    // One step of five is taken to see that they mean it.
    let factor = 192_000. / a.span as f64;
    assert!((factor - 360. / 216.).abs() < 0.02, "{factor}");
    assert_eq!(a.arrange.zoom, zoom, "only time");
    // Up and down changes the rows and not time.
    let span = a.span;
    slide(
        &mut a,
        3000,
        16,
        &[((x, y - 40.), (x, y - 90.)), ((x, y + 40.), (x, y + 90.))],
    )?;
    assert_eq!(a.span, span);
    assert!(a.arrange.zoom > zoom * 1.4, "{}", a.arrange.zoom);
    // Two fingers beside each other move it, exactly with them.
    let mid = under(&a, x);
    let way = -60.;
    slide(
        &mut a,
        6000,
        60,
        &[
            ((x - 60., y), (x - 60. + way, y)),
            ((x + 60., y), (x + 60. + way, y)),
        ],
    )?;
    assert!((under(&a, x + way) - mid).abs() < 2.);
    Ok(())
}
#[test]
fn a_flicked_view_runs_on_until_it_rests_or_is_caught() -> Result<()> {
    let mut a = wide(40)?;
    see(&mut a);
    let h = find(&a, Select(3));
    let (x, y) = (h.x + 30., h.y + 8.);
    let flick = |t: u64| {
        let (b, c, d) = (t + 20, t + 40, t + 45);
        format!(
            "{t} down finger 1 {x} {y}\n{b} move finger 1 {x} {}\n\
             {c} move finger 1 {x} {}\n{d} up finger 1 {x} {}",
            y - 40.,
            y - 90.,
            y - 90.
        )
    };
    hand(&mut a, &flick(0))?;
    let there = a.first;
    let mut t = 50;
    while a.touch.active() {
        a.touch_tick(Duration::from_millis(t))?;
        t += 16;
        assert!(t < 4000);
    }
    assert!(a.first > there + 3, "{there} {}", a.first);
    let rest = a.first;
    a.touch_tick(Duration::from_millis(t + 500))?;
    assert_eq!(a.first, rest);
    // A finger catches it, and does nothing else.
    a.first = 0;
    see(&mut a);
    hand(&mut a, &flick(10_000))?;
    a.touch_tick(Duration::from_millis(10_100))?;
    let selected = a.now.track;
    let p = (x, y);
    tap(&mut a, 10_110, p)?;
    let there = a.first;
    a.touch_tick(Duration::from_millis(11_000))?;
    assert_eq!((a.first, a.now.track), (there, selected));
    assert!(!a.touch.active());
    Ok(())
}
#[test]
fn one_finger_moves_a_clip_and_a_second_one_takes_that_back() -> Result<()> {
    let mut a = wide(3)?;
    see(&mut a);
    a.snap = false;
    let start = |a: &Studio| a.now.session.tracks[1].lane.clips[2].start;
    let was = start(&a);
    let p = at(&a, was + 8000, 1);
    let from = steps(&a);
    slide(&mut a, 0, 40, &[(p, (p.0 + 60., p.1))])?;
    assert!(start(&a) > was);
    assert_eq!(steps(&a), from + 1);
    a.action(Undo)?;
    see(&mut a);
    assert_eq!((start(&a), a.redo.len()), (was, 1));
    // The second finger comes 100 ms after the drag began.
    let (x, y) = p;
    let text = format!(
        "2000 down finger 1 {x} {y}\n2050 move finger 1 {} {y}\n2100 move finger 1 {} {y}\n\
         2200 down finger 2 {} {y}\n2230 move finger 2 {} {y}\n2400 up finger 2 {} {y}\n\
         2500 up finger 1 {} {y}",
        x + 20.,
        x + 40.,
        x + 200.,
        x + 150.,
        x + 150.,
        x + 40.
    );
    hand(&mut a, &text)?;
    assert_eq!(start(&a), was);
    assert_eq!((steps(&a), a.redo.len()), (from, 1), "as if it never was");
    Ok(())
}
#[test]
fn several_slots_launch_at_once_and_a_gate_plays_while_it_is_held() -> Result<()> {
    use launch::Part as G;
    use session::launcher::Mode;
    let mut a = wide(4)?;
    let s = &mut a.now.session;
    for i in 0..4 {
        s.set_slot(i, 0, Some(0))?;
        s.set_slot(i, 1, Some(1))?;
    }
    for i in 0..4 {
        for j in 0..2 {
            s.edit_slot(i, j, |c| {
                c.set_cue(|c| {
                    c.quantum = Some(session::launcher::Quantum::Off);
                    c.mode = if i == 3 { Mode::Gate } else { c.mode };
                })
            })?;
        }
    }
    a.action(Action::Tab(Tab::Tools(9)))?;
    see(&mut a);
    let cell = |a: &Studio, i, j| {
        let h = find(a, Grid(G::Cell(i, j)));
        (h.x + h.w - 12., h.y + h.h / 2.)
    };
    let mut s = Stage::new(a)?;
    let (p, q, r) = (cell(&s.a, 0, 0), cell(&s.a, 1, 1), cell(&s.a, 3, 0));
    let plays = |a: &Studio, i: usize| (0..2).find(|j| a.live.state(i, *j) == launch::Now::Playing);
    s.hand(&format!(
        "50 down finger 1 {} {}\n52 down finger 2 {} {}\n54 down finger 3 {} {}\n\
         120 up finger 1 {} {}\n125 up finger 2 {} {}",
        p.0, p.1, q.0, q.1, r.0, r.1, p.0, p.1, q.0, q.1
    ))?;
    let all = |a: &Studio| [0, 1, 2, 3].map(|i| [0, 1].map(|j| a.live.state(i, j)));
    assert_eq!(plays(&s.a, 0), Some(0), "{:?} {}", all(&s.a), s.a.status);
    assert_eq!(plays(&s.a, 1), Some(1));
    assert_eq!(plays(&s.a, 2), None);
    assert_eq!(plays(&s.a, 3), Some(0), "from the moment it is touched");
    s.hand(&format!("900 up finger 3 {} {}\n4000 hover pen 9 1 1", r.0, r.1))?;
    assert_eq!(plays(&s.a, 3), None);
    assert_eq!(plays(&s.a, 0), Some(0));
    Ok(())
}

#[test]
fn a_finger_launches_both_ways_and_lets_go() -> Result<()> {
    use launch::{Now, Part as G};
    use session::launcher::{Quantum, Release};
    for second in [false, true] {
        let mut a = wide(2)?;
        a.now.session.set_slot(0, 0, Some(0))?;
        a.now.session.edit_slot(0, 0, |c| {
            c.set_cue(|c| {
                // One of the ways alone does something when it is let go.
                let ours = Some(Release::Stop);
                match second {
                    true => c.other.release = ours,
                    false => c.release = ours,
                }
                (c.quantum, c.other.quantum) = (Some(Quantum::Off), Some(Quantum::Off));
            })
        })?;
        a.action(Action::Tab(Tab::Tools(9)))?;
        see(&mut a);
        let h = find(&a, Grid(G::Cell(0, 0)));
        let (x, y) = (h.x + h.w - 12., h.y + h.h / 2.);
        let mut s = Stage::new(a)?;
        s.a.modifiers(false, false, second);
        // It plays from the moment that it is touched, and for as long.
        s.hand(&format!("50 down finger 1 {x} {y}\n900 move finger 1 {x} {y}"))?;
        assert_eq!(s.a.live.state(0, 0), Now::Playing, "{}", s.a.status);
        let how = s.a.live.how(0, 0).unwrap();
        assert_eq!((how.second, how.release), (second, Some(Release::Stop)));
        s.hand(&format!("1000 up finger 1 {x} {y}\n4000 hover pen 9 1 1"))?;
        assert_eq!(s.a.live.state(0, 0), Now::Idle);
        assert!(s.a.live.owns(0) && s.a.live.held.is_empty());
    }
    Ok(())
}

// ------------------------------------------------------------- touch mode

/// The window as a mouse uses it, with one event.
fn mouse(a: &mut Studio, by: i32) {
    let e = Event::MouseMotion {
        timestamp: 0,
        window_id: 1,
        which: 0,
        mousestate: sdl2::mouse::MouseState::from_sdl_state(0),
        x: 300,
        y: 300,
        xrel: by,
        yrel: 0,
    };
    let fed = crate::touch::feed::read(&e, (1440., 900.), |_| true);
    a.touch_heard(&e, fed);
}
#[test]
fn sizes_for_fingers_come_with_a_finger_and_go_with_the_mouse() -> Result<()> {
    let mut a = wide(4)?;
    see(&mut a);
    let usual = find(&a, Mute(0));
    assert!(!a.touch_mode());
    let ruler = middle(find(&a, Seek));
    hand(&mut a, &format!("0 down finger 1 {} {}", ruler.0, ruler.1))?;
    see(&mut a);
    assert!(!a.touch_mode(), "nothing moves away while something is held");
    hand(&mut a, &format!("40 up finger 1 {} {}", ruler.0, ruler.1))?;
    see(&mut a);
    assert!(a.touch_mode());
    let large = find(&a, Mute(0));
    assert!(large.h > usual.h + 8. && large.w > usual.w + 8.);
    // A knock on the desk is no use of the mouse.
    mouse(&mut a, 1);
    see(&mut a);
    assert!(a.touch_mode());
    mouse(&mut a, 9);
    see(&mut a);
    assert!(!a.touch_mode());
    let again = find(&a, Mute(0));
    assert_eq!((again.x, again.y, again.w, again.h), (usual.x, usual.y, usual.w, usual.h));
    // The settings have the last word.
    a.touch_mode_step(1)?;
    assert_eq!(a.prefs.set.fingers, settings::Fingers::Off);
    tap(&mut a, 2000, ruler)?;
    see(&mut a);
    assert!(!a.touch_mode());
    a.touch_mode_step(1)?;
    mouse(&mut a, 40);
    see(&mut a);
    assert!(a.touch_mode());
    Ok(())
}
#[test]
fn a_tap_between_small_controls_enlarges_them_and_the_next_one_picks() -> Result<()> {
    let mut a = mixer(3)?;
    a.touch_window(1440., 900.);
    // Without the larger sizes, which would do without it here.
    a.prefs.set.fingers = settings::Fingers::Off;
    let lit = |a: &Studio| {
        let l = &a.now.session.tracks[1].lane;
        (l.mute, l.solo)
    };
    // Near the edge of a key, with another one beside it.
    let h = find(&a, Solo(1));
    let p = (h.x + 2., h.y + h.h / 2.);
    tap(&mut a, 0, p)?;
    assert_eq!(lit(&a), (false, false));
    let g = *a.touch_glass().context("a glass")?;
    // What was under the finger is still there, and larger.
    let q = |(x, y): (f32, f32)| (g.x + (x - g.from.0) * g.wide, g.y + (y - g.from.1) * g.wide);
    let m = middle(find(&a, Mute(1)));
    see(&mut a);
    tap(&mut a, 1000, q(m))?;
    assert_eq!(lit(&a), (true, false));
    assert!(a.touch_glass().is_some(), "it stays for the next one");
    tap(&mut a, 2000, q(p))?;
    assert_eq!(lit(&a), (true, true));
    // Beside it a tap only closes it.
    let away = (g.x + g.w + 60., g.y + g.h / 2.);
    let undo = a.undo.len();
    tap(&mut a, 3000, away)?;
    assert!(a.touch_glass().is_none() && a.undo.len() == undo);
    // It closes by itself too, and a pen has no need of it.
    tap(&mut a, 4000, p)?;
    assert!(a.touch_glass().is_some());
    a.touch_tick(Duration::from_millis(9200))?;
    assert!(a.touch_glass().is_none());
    let text = format!("9500 down pen 1 {0} {1}\n9540 up pen 1 {0} {1}", p.0, p.1);
    hand(&mut a, &text)?;
    assert_eq!(lit(&a), (true, false));
    Ok(())
}
#[test]
fn a_finger_that_rests_on_a_control_reads_about_it_and_changes_nothing() -> Result<()> {
    let mut a = mixer(3)?;
    a.prefs.set.fingers = settings::Fingers::On;
    see(&mut a);
    for what in [Solo(1), Volume(1)] {
        let (undo, p) = (a.undo.len(), middle(find(&a, what)));
        hand(&mut a, &format!("0 down finger 1 {} {}", p.0, p.1))?;
        a.touch_tick(Duration::from_millis(400))?;
        assert!(!a.touch_asks());
        a.touch_tick(Duration::from_millis(500))?;
        assert!(a.touch_asks() && a.hover == Some(what));
        see(&mut a);
        hand(&mut a, &format!("900 up finger 1 {} {}", p.0, p.1))?;
        assert!(!a.touch_asks() && a.hover.is_none());
        assert_eq!(a.undo.len(), undo);
        a.touch = Touch { finger: true, ..Touch::default() };
    }
    Ok(())
}
#[test]
fn the_settings_for_fingers_are_kept_and_change_at_once() -> Result<()> {
    let mut a = wide(2)?;
    a.open_settings()?;
    a.refresh_tools(740.);
    let row = |a: &Studio, name: &str| a.panel.tools.iter().position(|t| t.label == name);
    let k = row(&a, "Touch, pen").context("a way there")?;
    a.adjust(k, 1)?;
    a.refresh_tools(740.);
    assert_eq!(a.sheet(), Some(controls::Sheet::Touch));
    for (name, d) in [("Touch mode", 1), ("Enlarge", 1), ("Knobs", 1), ("Dots in an inch", 1)] {
        let (k, was) = (row(&a, name).context("a control")?, a.prefs.set.clone());
        a.adjust(k, d)?;
        a.refresh_tools(740.);
        assert_ne!(a.prefs.set, was, "{name}");
    }
    let k = row(&a, "Back to settings").context("a way back")?;
    a.adjust(k, 1)?;
    a.refresh_tools(740.);
    assert_eq!(a.sheet(), Some(controls::Sheet::Settings));
    Ok(())
}
#[test]
fn a_low_mixer_still_has_faders_that_go_up_and_down() -> Result<()> {
    use super::super::shell_tests::look;
    let mut a = mixer(1)?;
    let bus = a.now.session.routing.buses.len();
    a.now.session.routing.buses.push(crate::audio::routing::Bus {
        id: 7,
        name: "Low".into(),
        ..Default::default()
    });
    a.prefs.set.fingers = settings::Fingers::On;
    a.prefs.set.turn = settings::Turn::Round;
    a.touch_window(1160., 740.);
    let small = |a: &mut Studio| (0..2).for_each(|_| drop(look(a, (1160, 740))));
    small(&mut a);
    // The panel as somebody leaves it who wants to see more tracks.
    a.perform(commands::index("view.dock-shorter"))?;
    small(&mut a);
    let strip = |h: &&Hit| matches!(h.action, Strip(mixer::Part::Volume(_)));
    let all = [
        *a.hits.iter().rfind(|h| h.action == Volume(0)).context("a track")?,
        *a.hits.iter().rfind(strip).context("a bus")?,
        *a.hits.iter().rfind(|h| h.action == Master && h.y > 300.).context("the master")?,
    ];
    let now = |a: &Studio, n: usize| match n {
        0 => level(a, 0) as f32,
        1 => a.now.session.routing.buses[bus].gain as f32,
        _ => a.now.session.master,
    };
    for (n, h) in all.iter().enumerate() {
        assert!(h.h < h.w * 1.3, "it is low: {h:?}");
        let (p, from) = (middle(*h), now(&a, n));
        let t = n as u64 * 4000;
        slide(&mut a, t, 20, &[(p, (p.0, p.1 + 20.))])?;
        let low = now(&a, n);
        assert!(low < from - 0.05, "{n}: {from} to {low}");
        small(&mut a);
        slide(&mut a, t + 2000, 20, &[(p, (p.0 + 20., p.1))])?;
        assert!((now(&a, n) - low).abs() < 0.02, "{n}: {low} to {}", now(&a, n));
        small(&mut a);
    }
    Ok(())
}
