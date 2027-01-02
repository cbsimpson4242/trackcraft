// SPDX-License-Identifier: GPL-3.0-or-later
//! Operators of events to look at: small signs in their corner, a line for
//! every attack, passes that they rest in, and the page that changes them.
use super::*;
use crate::session::{
    events::Piece,
    notefx::{Occurrence, Operators, Play},
};
use std::collections::HashMap;

/// Height of the names of the pages.
pub const PAGES: f32 = 17.;
/// Side of a sign, with its dark ground around it.
const SIGN: f32 = 9.;
/// Draws one, with its corner at a place.
type Sign = fn(&mut Draw<'_>, &Operators, f32, f32);

/// Signs for what an event has, from the right: chance, condition, recurrence
/// and repeats. Little room leaves the mark that notes have.
pub fn row(d: &mut Draw<'_>, e: &Clip, (l, r): (f32, f32), top: f32) {
    let o = e.acts();
    if o.is_default() || r - l < 7. {
        return;
    }
    let (ux, uy) = d.unit();
    let y = d.py(top + 3.);
    let signs: [(bool, Sign); 4] = [
        (o.repeats > 1 || o.rate > 0, repeats),
        (o.cycles > 1, passes),
        (o.occurrence != Occurrence::Always, condition),
        (o.chance < 100, chance),
    ];
    let count = signs.iter().filter(|s| s.0).count() as f32;
    if r - l < count * (SIGN + 2.) + 6. {
        let x = d.px(r - 2. * ux);
        d.rect(x - 5. * ux, y, 5. * ux, 5. * uy, 0., INK);
        d.rect(x - 4. * ux, y, 4. * ux, 4. * uy, 0., TEXT);
        return;
    }
    let mut x = d.px(r - 3. - count * (SIGN + 2.));
    for (_, sign) in signs.iter().filter(|s| s.0) {
        d.rect(x, y, SIGN + 2., SIGN + 2., 0., INK);
        sign(d, &o, x + 1., y + 1.);
        x += SIGN + 2.;
    }
}
/// A glass that is as full as the event is likely.
fn chance(d: &mut Draw<'_>, o: &Operators, x: f32, y: f32) {
    let (ux, uy) = d.unit();
    d.rect(x + 1., y, SIGN - 2., SIGN, 0., TEXT);
    let (w, h) = (SIGN - 2. - 2. * ux, SIGN - 2. * uy);
    let empty = h * (1. - f32::from(o.chance) / 100.);
    d.rect(x + 1. + ux, y + uy, w, empty, 0., INK);
}
/// A diamond: full if it plays then, empty if it plays at all other times.
fn condition(d: &mut Draw<'_>, o: &Operators, x: f32, y: f32) {
    use Occurrence::{NotFill, NotFirst, NotPrevious};
    let m = SIGN / 2.;
    let around = |r: f32| [(x + m, y + m - r), (x + m + r, y + m), (x + m, y + m + r), (x + m - r, y + m)];
    d.poly(&around(m), TEXT);
    if matches!(o.occurrence, NotFirst | NotFill | NotPrevious) {
        d.poly(&around(m - 1.8), INK);
    }
}
/// A dot for every pass of the pattern, bright where it plays.
fn passes(d: &mut Draw<'_>, o: &Operators, x: f32, y: f32) {
    let (ux, uy) = d.unit();
    let columns = if o.cycles > 4 { 4 } else { o.cycles.max(2) };
    let (w, h) = (SIGN / f32::from(columns), if o.cycles > 4 { SIGN / 2. } else { SIGN });
    for i in 0..o.cycles {
        let (cx, cy) = (x + f32::from(i % columns) * w, y + f32::from(i / columns) * h);
        let on = o.mask >> i & 1 != 0;
        d.rect(cx, cy, w - ux, h - uy, 0., if on { TEXT } else { FAINT });
    }
}
/// Bars that come closer and grow as the repeats do.
fn repeats(d: &mut Draw<'_>, o: &Operators, x: f32, y: f32) {
    let ux = d.unit().0;
    for i in 0..3u8 {
        let part = f32::from(i) / 3.;
        let place = part.powf(2f32.powf(-f32::from(o.curve) / 50.));
        let fall = f32::from(o.ramp) / 100. * if o.ramp < 0 { part * 1.2 } else { 0.8 - part * 1.2 };
        let h = SIGN * (1. - fall.abs().min(0.7));
        d.rect(d.px(x + place * SIGN), y + SIGN - h, 2. * ux, h, 0., TEXT);
    }
}

/// A line in the editor where every later attack of an event begins.
pub fn attacks(d: &mut Draw<'_>, v: &View<'_>, g: &Stage, s: &Scene, sections: &[Section]) {
    let Some(pass) = v.session.pass_of(s.track, s.place, sections) else { return };
    let Some(reel) = &s.c.reel else { return };
    let a = g.area;
    let ux = d.unit().0;
    for (k, e) in near(g, s.events()) {
        let o = e.acts();
        if o.repeats <= 1 && o.rate == 0 {
            continue;
        }
        let mut last = d.px(g.x(e.start as f64));
        reel.attacks(&pass, k, |at| {
            let x = d.px(g.x(at as f64));
            if x - last >= 3. * ux && x > a.x && x < a.x + a.w {
                last = x;
                d.wash(x, a.y, ux, a.h, TEXT, 110);
            }
        });
    }
}

/// What the operators let through of a clip in the arrangement: by round and
/// event the attacks that are heard.
pub struct Heard(HashMap<(u64, usize), Vec<u64>>);
pub fn heard(v: &View<'_>, (i, k): (usize, usize), c: &Clip, seen: (u64, u64)) -> Option<Heard> {
    let reel = c.reel.as_ref().filter(|r| r.acting() && seen.0 < seen.1)?;
    let sections = v.session.sections();
    let pass = v.session.pass_of(i, Place::Clip(k), &sections)?;
    let mut all: HashMap<_, Vec<u64>> = HashMap::new();
    let mut count = 0;
    let _ = reel.each_heard(&pass, seen, |h| {
        all.entry((h.round, h.event)).or_default().push(h.begins);
        count += 1;
        if count > 4 * MOST { Err(()) } else { Ok(()) }
    });
    (count <= 4 * MOST).then_some(Heard(all))
}
impl Heard {
    /// Events that rest in this round are covered, others show their attacks.
    pub fn draw(&self, d: &mut Draw<'_>, g: &Stage, p: &Piece, (y, h): (f32, f32)) {
        let (l, r) = (d.px(g.x(p.at as f64)), d.px(g.x((p.at + p.len) as f64)));
        let Some(all) = self.0.get(&(p.round, p.event)) else {
            return d.wash(l, y, r - l, h, WELL, 170);
        };
        let ux = d.unit().0;
        let mut last = l;
        for at in all {
            let x = d.px(g.x(*at as f64));
            if x - last >= 3. * ux && x < r {
                last = x;
                d.wash(x, y, ux, h, TEXT, 110);
            }
        }
    }
}

/// The names of the pages. Returns what they leave for the page.
pub fn pages(d: &mut Draw<'_>, v: &View<'_>, own: &Events, (x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32) {
    let now = Side::ALL.iter().position(|p| *p == own.panel).unwrap_or(0) as i8;
    let stretch = v.studio.stretch_shown();
    let own = |(n, p): (usize, Side)| {
        let part = Part::Do(Key::Panel(n as i8 - now));
        (p.name(), Action::Event(part), p == own.panel && !stretch)
    };
    // The page of modes is the audio editor's, and stands here as one of them.
    let last = ("Stretch", super::stretch::run("stretch.page"), stretch);
    let gap = 4.;
    let each = (w + gap) / (Side::ALL.len() + 1) as f32;
    for (n, (name, action, on)) in Side::ALL.into_iter().enumerate().map(own).chain([last]).enumerate() {
        let (cx, cw) = (x + n as f32 * each, each - gap);
        key(d, cx, y + 4., cw, PAGES - 3., on, LIT, heat(v, action));
        let label = fit(d, name, 10., cw - 10.);
        let room = (cw - d.measure(&label, 10.)) / 2.;
        d.text(cx + room, y + 4. + (PAGES - 3.) / 2., 10., &label, if on { TEXT } else { MID });
        d.hit(action, cx, y + 4., cw, PAGES - 3.);
    }
    (y + PAGES, h - PAGES)
}
/// The page with the operators of the chosen events.
pub fn pane(d: &mut Draw<'_>, v: &View<'_>, own: &Events, s: &Scene, at: (f32, f32, f32, f32)) {
    let all: Vec<Operators> = own.picks.iter().filter_map(|k| s.events().get(*k)).map(Clip::acts).collect();
    let o = all.first().copied().unwrap_or_default();
    // Chosen events that differ say so.
    let say = |f: &dyn Fn(&Operators) -> String| {
        let first = f(&o);
        match all.iter().all(|o| f(o) == first) {
            true => first,
            false => lang::say("Mixed").into(),
        }
    };
    let signed = |x: i8| if x == 0 { "0".into() } else { told!("{x:+}", x) };
    let any = |f: fn(&Operators) -> bool| all.iter().any(f);
    let knob = |a: Act, name: &'static str, value: String, on: bool| (Part::Knob(Dial::Act(a)), name, value, on);
    let go = Part::Do;
    // Names stay whole. A long chord is in the status line.
    let run = |k: Key, name: &'static str| {
        let chord = key_of(v, Action::Event(Part::Do(k)));
        let room = d.measure(name, 11.) + d.measure(&chord, 10.) + 18. <= at.2 / 3. - 4.;
        (go(k), name, if room { chord } else { String::new() }, false)
    };
    let pass = |i: u8, name: &'static str| {
        let plays = |o: &Operators| i < o.cycles && o.mask >> i & 1 != 0;
        let value = say(&|o| match (i < o.cycles, plays(o)) {
            (false, _) => "-".into(),
            (_, true) => lang::say("Plays").into(),
            _ => lang::say("Rests").into(),
        });
        let on = all.iter().any(|o| o.cycles > 1 && plays(o));
        (go(Key::Turn(Some(i))), name, value, on)
    };
    let fills = Play::FILLS.iter().find(|f| f.0 == v.session.play.fill);
    let slices = on_slices(own.slices);
    let rows: [(Part, &str, String, bool); 21] = [
        knob(Act::Chance, "Chance", say(&|o| told!("{chance}%", chance = o.chance)), any(|o| o.chance < 100)),
        (go(Key::When(1)), "Plays", say(&|o| lang::say(o.occurrence.name()).into()), any(|o| o.occurrence != Occurrence::Always)),
        (go(Key::Fills(1)), "Fills", fills.map_or("-", |f| f.1).into(), v.session.play.fill > 0),
        knob(Act::Passes, "Passes", say(&|o| o.cycles.to_string()), any(|o| o.cycles > 1)),
        pass(0, "Pass 1"),
        pass(1, "Pass 2"),
        pass(2, "Pass 3"),
        pass(3, "Pass 4"),
        pass(4, "Pass 5"),
        pass(5, "Pass 6"),
        pass(6, "Pass 7"),
        pass(7, "Pass 8"),
        knob(Act::Repeats, "Repeats", say(&|o| if o.rate > 0 { "-".into() } else { o.repeats.to_string() }), any(|o| o.repeats > 1 && o.rate == 0)),
        knob(Act::Rate, "Rate", say(&|o| lang::say(rate_name(o.rate)).into()), any(|o| o.rate > 0)),
        knob(Act::Timing, "Speed up", say(&|o| signed(o.curve)), any(|o| o.curve != 0)),
        knob(Act::Loudness, "Louder", say(&|o| signed(o.ramp)), any(|o| o.ramp != 0)),
        (go(Key::OnSlices(1)), "On slices", crate::lang::say(slices.0).into(), !slices.1.is_default()),
        run(Key::Plain, "Remove"),
        run(Key::Reseed, "New seed"),
        run(Key::WriteOut(false), "Write out"),
        run(Key::Help, "Keys"),
    ];
    cells(d, v, rows, at);
    // The pass that the key switches.
    let marked = Action::Event(go(Key::Turn(Some(own.pass))));
    if let Some((x, y, w)) = d.hits.iter().rev().find(|h| h.action == marked).map(|h| (h.x, h.y, h.w)) {
        let uy = d.unit().1;
        d.rect(x + 6., y + 1., w - 12., 2. * uy, 0., HOT);
    }
}

pub fn describe(a: Act) -> &'static str {
    match a {
        Act::Chance => "How often the chosen events play: drag up or down",
        Act::Passes => "Loop passes after which the pattern begins again: drag up or down",
        Act::Repeats => "How often the chosen events start in their length: drag up or down",
        Act::Rate => "A steady rate for the repeats, in place of a number: drag up or down",
        Act::Timing => "Above zero the repeats speed up, below they slow down: drag up or down",
        Act::Loudness => "Above zero the repeats grow louder, below they fade: drag up or down",
    }
}
