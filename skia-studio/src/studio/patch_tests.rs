// SPDX-License-Identifier: GPL-3.0-or-later
//! The canvas without a window: every gesture and key on the editing model,
//! then the same within a project.
use super::*;
use sdl2::keyboard::{Keycode as K, Mod};

#[path = "patch/marks_tests.rs"]
mod marks;

/// What a key does on the canvas, or in a list that is open on it.
fn patch_key(k: K, m: Mod, typing: bool) -> Option<Key> {
    let here = match typing {
        true => commands::Context::Modules,
        false => commands::Context::Canvas,
    };
    let i = keymap::Keymap::default().find(&[here], keymap::Chord::of(k, m))?;
    patch_run(i)
}
fn patch_run(i: usize) -> Option<Key> {
    match commands::registry().list[i].run {
        commands::Run::Patch(k) => Some(k),
        _ => None,
    }
}
/// The same on the page now on show.
fn takes(a: &Studio, k: K, m: Mod) -> Option<Key> {
    patch_run(a.resolve(keymap::Chord::of(k, m))?)
}

const NONE: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
};
const SHIFT: Mods = Mods {
    shift: true,
    ..NONE
};
const ALT: Mods = Mods { alt: true, ..NONE };

/// A canvas with its patch and every version it had, as undo would keep them.
struct Desk {
    c: Canvas,
    p: Patch,
    past: Vec<(&'static str, Patch)>,
    said: String,
    turns: Vec<(u16, u8, f32)>,
}
impl Desk {
    fn new(p: Patch) -> Self {
        let mut c = Canvas {
            area: Area {
                x: 100.,
                y: 50.,
                w: 1000.,
                h: 600.,
            },
            ..Canvas::default()
        };
        c.fit(&p);
        Self {
            c,
            p,
            past: vec![],
            said: String::new(),
            turns: vec![],
        }
    }
    fn take(&mut self, out: Outcome) {
        match out {
            Outcome::Edit(label, p) => {
                p.check().unwrap();
                assert!(*p != self.p, "{label} changed nothing");
                self.past.push((label, std::mem::replace(&mut self.p, *p)));
            }
            Outcome::Say(text) => self.said = text,
            Outcome::Turn(id, i, v) => self.turns.push((id, i, v)),
            _ => {}
        }
    }
    fn key(&mut self, k: Key) {
        let out = self.c.key(&self.p, k, false).unwrap();
        self.take(out);
    }
    fn keys(&mut self, all: &[Key]) {
        all.iter().for_each(|k| self.key(*k));
    }
    fn fails(&mut self, k: Key) -> String {
        self.c.key(&self.p, k, false).unwrap_err().to_string()
    }
    /// Window position of a place on a node.
    fn on(&self, id: u16, x: f32, y: f32) -> (f32, f32) {
        let i = self.p.index_of(id).unwrap();
        let at = places(&self.p)[i];
        self.c
            .screen(at[0] as f32 * GRID + x, at[1] as f32 * GRID + y)
    }
    fn head(&self, id: u16) -> (f32, f32) {
        self.on(id, 30., 10.)
    }
    fn input(&self, id: u16, i: usize) -> (f32, f32) {
        let q = shape(self.p.node(id).unwrap().kind).input(i);
        self.on(id, q.0 + 2., q.1)
    }
    fn output(&self, id: u16, i: usize) -> (f32, f32) {
        let q = shape(self.p.node(id).unwrap().kind).output(i);
        self.on(id, q.0 - 2., q.1)
    }
    fn knob(&self, id: u16, i: usize) -> (f32, f32) {
        let a = shape(self.p.node(id).unwrap().kind).knobs[i];
        self.on(id, a.x + a.w / 2., a.y + 12.)
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32), m: Mods) {
        let out = self.c.press(&self.p, from.0, from.1, m);
        self.take(out);
        for i in 1..=5 {
            let t = i as f32 / 5.;
            let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            let out = self.c.motion(&self.p, x, y, m);
            self.take(out);
        }
        let out = self.c.release(&self.p, to.0, to.1).unwrap();
        self.take(out);
    }
    fn click(&mut self, at: (f32, f32), m: Mods) {
        self.c.click = None;
        let out = self.c.press(&self.p, at.0, at.1, m);
        self.take(out);
        // As the page does it, which asks with a list first.
        let out = match self.c.clicked() {
            Some(_) => self.c.release(&self.p, at.0, at.1).and_then(|_| self.c.switch(&self.p)),
            None => self.c.release(&self.p, at.0, at.1),
        };
        self.take(out.unwrap());
    }
    fn type_in(&mut self, text: &str) {
        self.c.text(text);
    }
    /// Add a module by name with keys alone. Returns its address.
    fn add(&mut self, name: &str) -> u16 {
        self.key(Key::Add);
        self.type_in(name);
        self.key(Key::Accept(false));
        self.p.nodes.last().unwrap().id
    }
}
fn wire(from: u16, output: u8, to: u16, input: u8) -> Cable {
    Cable {
        from,
        output,
        to,
        input,
        amount: 1.,
    }
}

#[test]
fn every_part_of_every_module_can_be_hit() {
    for &kind in Kind::ALL {
        let mut p = Patch::default();
        p.add(Node::new(kind)).unwrap();
        for zoom in [0.4, 1., 1.7] {
            let mut d = Desk::new(p.clone());
            d.c.view.zoom = zoom;
            let (info, s) = (kind.info(), shape(kind));
            let find = |at: (f32, f32)| d.c.find(&d.p, at.0, at.1);
            assert_eq!(find(d.head(0)), Spot::Node(0), "{kind:?}");
            for i in 0..info.ins.len() {
                assert_eq!(find(d.input(0, i)), Spot::In(0, i as u8), "{kind:?}");
            }
            for i in 0..info.outs.len() {
                assert_eq!(find(d.output(0, i)), Spot::Out(0, i as u8), "{kind:?}");
            }
            for i in 0..s.knobs.len() {
                assert_eq!(find(d.knob(0, i)), Spot::Knob(0, i as u8), "{kind:?}");
            }
            // Everything lies inside, and nothing covers anything else.
            let inside = |a: &Area| a.x >= 0. && a.x + a.w <= s.w && a.y > HEAD && a.y + a.h <= s.h;
            assert!(s.knobs.iter().all(inside), "{kind:?}");
            let last = info.ins.len().max(info.outs.len());
            assert!(s.input(last).1 <= s.h + ROW, "{kind:?}");
            if let Some(b) = s.bars {
                assert!(inside(&b));
                let len = d.p.nodes[0].params[0] as usize;
                for i in 0..len {
                    let at = d.on(0, b.x + b.w * (i as f32 + 0.5) / len as f32, b.y + 9.);
                    assert_eq!(find(at), Spot::Step(0, i as u8));
                }
            }
            if let Some(a) = s.curve {
                assert!(inside(&a));
                match kind.drawn() {
                    None => assert_eq!(find(d.on(0, a.x + 20., a.y + 20.)), Spot::Pad(0)),
                    Some(from) => {
                        let c = modular::curve::Curve::new(&d.p.nodes[0].params[from..]);
                        for k in 0..c.count() {
                            let q = c.place(k);
                            // The last pixel belongs to what lies beside it.
                            let x = a.x + (a.w * q.0).clamp(1., a.w - 2.);
                            let y = a.y + (a.h * (0.5 - q.1 / 2.)).clamp(1., a.h - 2.);
                            assert_eq!(find(d.on(0, x, y)), Spot::Point(0, k as u8), "{kind:?}");
                        }
                    }
                }
            }
            assert_eq!(find(d.on(0, -30., -20.)), Spot::Empty);
        }
        // Knobs, steps and points together are all of its settings. The knobs
        // for a number of points go on with a setting of their own.
        let on = (0..shape(kind).knobs.len() as u8).filter(|i| beyond(kind, *i).is_some());
        let rest = match kind.drawn() {
            _ if kind.sequence() => STEPS,
            Some(_) => modular::POINTS * POINT + 1 + on.count(),
            None => 0,
        };
        assert_eq!(shape(kind).knobs.len() + rest, kind.info().params.len());
    }
}

#[test]
fn patches_are_laid_out_without_overlap() {
    for (i, name) in PRESETS.iter().enumerate() {
        let p = Patch::preset(i);
        let all = places(&p);
        let boxes: Vec<Area> = (p.nodes.iter().zip(&all))
            .map(|(n, at)| Area {
                x: at[0] as f32 * GRID,
                y: at[1] as f32 * GRID,
                w: shape(n.kind).w,
                h: shape(n.kind).h,
            })
            .collect();
        for (i, a) in boxes.iter().enumerate() {
            for b in &boxes[..i] {
                let apart =
                    a.x >= b.x + b.w || b.x >= a.x + a.w || a.y >= b.y + b.h || b.y >= a.y + a.h;
                assert!(apart, "{name}: {a:?} covers {b:?}");
            }
        }
        // Signals run from left to right, except around loops.
        let back = p.cables.iter().filter(|c| {
            let at = |id| all[p.index_of(id).unwrap()][0];
            at(c.from) >= at(c.to)
        });
        assert!(back.count() <= usize::from(i == 4) * 2, "{name}");
    }
}

#[test]
fn cables_are_drawn_moved_and_taken_away() {
    let mut p = Patch::default();
    for kind in [Kind::Saw, Kind::Adsr, Kind::Vca, Kind::Output] {
        p.add(Node::new(kind)).unwrap();
    }
    for (n, at) in p.nodes.iter_mut().zip([[0, 0], [0, 30], [40, 0], [70, 0]]) {
        n.at = Some(at);
    }
    let mut d = Desk::new(p);
    // From an output to an input, and from an input to an output.
    d.drag(d.output(0, 0), d.input(2, 0), NONE);
    assert_eq!(d.p.cables, [wire(0, 0, 2, 0)]);
    d.drag(d.input(2, 1), d.output(1, 0), NONE);
    assert_eq!(d.p.cables[1], wire(1, 0, 2, 1));
    // Dropped on a node, the best free port takes it.
    d.drag(d.output(2, 0), d.head(3), NONE);
    assert_eq!(d.p.cables[2], wire(2, 0, 3, 0));
    assert_eq!(d.past.len(), 3);
    // Two outputs do not go together, and one cable is enough.
    let (a, b) = (d.output(0, 0), d.output(1, 0));
    d.c.press(&d.p, a.0, a.1, NONE);
    d.c.motion(&d.p, b.0, b.1, NONE);
    assert!(d.c.release(&d.p, b.0, b.1).is_err());
    assert!(d.c.grab().is_none() && d.past.len() == 3);
    // Taking hold of a connected input lifts the cable. Letting go at once
    // changes nothing, elsewhere on the canvas removes it.
    d.click(d.input(2, 1), NONE);
    assert_eq!(d.p.cables.len(), 3);
    d.drag(d.input(2, 1), d.input(0, 1), NONE);
    assert_eq!(d.p.cables[2], wire(1, 0, 0, 1));
    d.drag(d.input(0, 1), d.on(3, 0., 300.), NONE);
    assert_eq!(d.p.cables.len(), 2);
    assert_eq!(d.past.last().unwrap().0, "Cable removed");
    // With Shift a second cable starts at the same input.
    d.drag(d.input(2, 0), d.output(1, 0), SHIFT);
    assert_eq!(d.p.cables[2], wire(1, 0, 2, 0));
    // A cable itself is picked, turned and removed.
    let middle = {
        let all = places(&d.p);
        let a = Canvas::port(&d.p, &all, End::Out(2, 0)).unwrap();
        let b = Canvas::port(&d.p, &all, End::In(3, 0)).unwrap();
        let q = along(&curve(a, b), 0.5);
        d.c.screen(q.0, q.1)
    };
    assert_eq!(
        d.c.find(&d.p, middle.0, middle.1),
        Spot::Cable(wire(2, 0, 3, 0))
    );
    d.drag(middle, (middle.0, middle.1 + 50.), NONE);
    assert_eq!(d.p.cables[1].amount, 0.5);
    assert_eq!(d.past.last().unwrap().0, "Cable amount changed");
    let out = d.c.secondary(&d.p, middle.0, middle.1);
    d.take(out);
    assert_eq!(d.p.cables.len(), 2);
    // A right click on a port takes all of its cables.
    let at = d.input(2, 0);
    let out = d.c.secondary(&d.p, at.0, at.1);
    d.take(out);
    assert!(d.p.cables.is_empty());
}

#[test]
fn a_cable_dropped_on_nothing_asks_for_a_module() {
    let mut d = Desk::new(Patch::default());
    let osc = d.add("saw");
    let to = d.on(osc, 400., 40.);
    d.drag(d.output(osc, 0), to, NONE);
    let popup = d.c.popup.as_ref().unwrap();
    // Nothing without an input is offered.
    assert!(popup.rows.iter().all(|&i| popup.all[i].label != "Constant"));
    d.type_in("ladder");
    d.key(Key::Accept(false));
    let new = d.p.nodes[1].clone();
    assert_eq!(
        (new.kind, d.p.cables.clone()),
        (Kind::Ladder, vec![wire(osc, 0, new.id, 0)])
    );
    // Both came in one step.
    assert_eq!(d.past.len(), 2);
    // From an input only modules with an output, joined at a fitting one.
    let to = d.on(new.id, -300., 200.);
    d.drag(d.input(new.id, 1), to, NONE);
    let popup = d.c.popup.as_ref().unwrap();
    assert!(popup
        .rows
        .iter()
        .all(|&i| popup.all[i].label != "Audio out"));
    d.type_in("note");
    d.key(Key::Accept(false));
    assert_eq!(d.p.cables[1], wire(d.p.nodes[2].id, 0, new.id, 1));
}

#[test]
fn nodes_are_chosen_moved_and_snapped() {
    let mut p = Patch::preset(2);
    settle(&mut p);
    let mut d = Desk::new(p);
    let before = d.p.clone();
    let z = d.c.view.zoom;
    let from = d.head(0);
    d.drag(from, (from.0 + 83. * z, from.1 - 21. * z), NONE);
    let at = |p: &Patch, id| p.node(id).unwrap().at.unwrap();
    let old = at(&before, 0);
    assert_eq!(at(&d.p, 0), [old[0] + 10, old[1] - 3]);
    assert_eq!(d.p.cables, before.cables);
    assert_eq!(d.past.len(), 1, "one drag is one step");
    // Shift chooses more, and all of them move together.
    d.click(d.head(1), SHIFT);
    d.click(d.head(4), SHIFT);
    assert_eq!(d.c.chosen, [0, 1, 4]);
    let was: Vec<_> = [0, 1, 4].map(|id| at(&d.p, id)).to_vec();
    let from = d.head(1);
    d.drag(from, (from.0, from.1 + 40. * z), NONE);
    for (id, was) in [0, 1, 4].iter().zip(was) {
        assert_eq!(at(&d.p, *id), [was[0], was[1] + 5]);
    }
    // A plain click picks one of them, Shift takes one out again.
    d.click(d.head(4), NONE);
    assert_eq!(d.c.chosen, [4]);
    d.click(d.head(4), SHIFT);
    assert!(d.c.chosen.is_empty());
    // A frame around everything, and with Shift around some more.
    let (l, t) = (d.c.area.x + 1., d.c.area.y + 1.);
    let (r, b) = (l + 997., t + 597.);
    d.drag((l, t), (r, b), NONE);
    assert_eq!(d.c.chosen.len(), d.p.nodes.len());
    d.click((l, t), NONE);
    assert!(d.c.chosen.is_empty());
    d.click(d.head(8), NONE);
    let (a, b) = (d.on(0, -9., -5.), d.on(0, 60., 40.));
    d.drag(a, b, SHIFT);
    assert_eq!(d.c.chosen, [8, 0]);
    // Moving something without a place settles all the others first.
    let mut d = Desk::new(Patch::preset(2));
    let there = places(&d.p);
    let from = d.head(3);
    d.drag(from, (from.0 + 40., from.1), NONE);
    for (i, n) in d.p.nodes.iter().enumerate() {
        assert_eq!(n.at.unwrap() == there[i], n.id != 3);
    }
}

#[test]
fn settings_turn_under_the_pointer() {
    let mut d = Desk::new(Patch::preset(8));
    let ladder =
        d.p.nodes
            .iter()
            .find(|n| n.kind == Kind::Ladder)
            .unwrap()
            .id;
    let value = |d: &Desk, i: usize| d.p.node(ladder).unwrap().params[i];
    let from = d.knob(ladder, 0);
    let old = value(&d, 0);
    d.drag(from, (from.0, from.1 - 30.), NONE);
    let s = &Kind::Ladder.info().params[0];
    let moved = s.norm(value(&d, 0)) - s.norm(old);
    assert!((moved - 0.2).abs() < 1e-3, "{moved}");
    // Heard on the way, one step in the end.
    assert!(d.turns.len() >= 3 && d.turns.last().unwrap().2 == value(&d, 0));
    assert_eq!((d.past.len(), d.past[0].0), (1, "Setting changed"));
    // Shift is finer.
    let old = s.norm(value(&d, 0));
    d.drag(from, (from.0, from.1 - 30.), SHIFT);
    assert!((s.norm(value(&d, 0)) - old - 0.025).abs() < 1e-3);
    // A click on a choice takes the next, a right click the one before.
    d.click(d.knob(ladder, 3), NONE);
    assert_eq!(value(&d, 3), 1.);
    let at = d.knob(ladder, 3);
    let out = d.c.secondary(&d.p, at.0, at.1);
    d.take(out);
    assert_eq!(value(&d, 3), 0.);
    // Knobs do nothing on a click and go back to normal on a right click.
    let steps = d.past.len();
    d.click(from, NONE);
    assert_eq!(d.past.len(), steps);
    let out = d.c.secondary(&d.p, from.0, from.1);
    d.take(out);
    assert_eq!(value(&d, 0), 1000.);
    // The header switches the node off and on.
    let at = d.head(ladder);
    let out = d.c.secondary(&d.p, at.0, at.1);
    d.take(out);
    assert!(!d.p.node(ladder).unwrap().on);

    // One stroke draws several steps of a sequence.
    let mut p = Patch::default();
    p.add(Node::new(Kind::Steps)).unwrap();
    let mut d = Desk::new(p);
    let b = shape(Kind::Steps).bars.unwrap();
    let from = d.on(0, b.x + 4., b.y + 1.);
    let to = d.on(0, b.x + b.w - 4., b.y + 1.);
    let out = d.c.press(&d.p, from.0, from.1, NONE);
    d.take(out);
    for i in 1..=60 {
        let x = from.0 + (to.0 - from.0) * i as f32 / 60.;
        let out = d.c.motion(&d.p, x, from.1, NONE);
        d.take(out);
    }
    let out = d.c.release(&d.p, to.0, to.1).unwrap();
    d.take(out);
    let steps = &d.p.nodes[0].params[STEP_HEAD..];
    assert!(steps[..16].iter().all(|v| *v > 0.9) && steps[16..].iter().all(|v| *v == 0.));
    assert_eq!((d.past.len(), d.turns.len()), (1, 16));
}

#[test]
fn the_view_scrolls_zooms_and_fits() {
    let mut d = Desk::new(Patch::preset(8));
    for n in &d.p.nodes {
        let i = d.p.index_of(n.id).unwrap();
        let at = places(&d.p)[i];
        let (x, y) = d.c.screen(at[0] as f32 * GRID, at[1] as f32 * GRID);
        assert!(d.c.area.has(x, y), "{:?} is out of view", n.kind);
    }
    let under = d.c.world(400., 300.);
    d.c.zoom(2., 400., 300.);
    let now = d.c.world(400., 300.);
    assert!((under.0 - now.0).abs() < 0.01 && (under.1 - now.1).abs() < 0.01);
    for _ in 0..40 {
        d.c.zoom(2., 400., 300.);
    }
    assert_eq!(d.c.view.zoom, 2.);
    // Alt drags the canvas along with the pointer.
    d.key(Key::Fit);
    let empty = (d.c.area.x + 3., d.c.area.y + 3.);
    let under = d.c.world(empty.0, empty.1);
    d.drag(empty, (500., 400.), ALT);
    let now = d.c.world(500., 400.);
    assert!((under.0 - now.0).abs() < 0.1 && (under.1 - now.1).abs() < 0.1);
    assert!(d.past.is_empty() && d.c.chosen.is_empty());
    // Focus brings a node back into view.
    d.c.pan(1e6, 0.);
    d.key(Key::Tab(1));
    let id = d.c.focus.unwrap();
    let at = d.head(id);
    assert!(d.c.area.has(at.0, at.1));
    d.keys(&[Key::Zoom(-1), Key::Pan(1, 0), Key::Pan(0, -1), Key::Zoom(1)]);
    assert!(d.past.is_empty());
}

/// Oscillator, envelope, amplifier and output, wired and set without the
/// pointer.
#[test]
fn a_patch_can_be_built_with_keys_alone() {
    let mut d = Desk::new(Patch::default());
    assert!(!d.p.enabled);
    let osc = d.add("saw");
    assert!(d.p.enabled && d.p.node(osc).unwrap().kind == Kind::Saw);
    assert_eq!((d.c.focus, d.c.at), (Some(osc), At::Body));
    // Enter goes to the output, again starts a cable there.
    d.keys(&[Key::Enter, Key::Enter]);
    assert_eq!(d.c.wire.unwrap().end, End::Out(osc, 0));
    d.key(Key::Escape);
    assert!(d.c.wire.is_none());
    let vca = d.add("vca");
    let env = d.add("adsr");
    let out = d.add("audio out");
    for (id, at) in [
        (osc, [0, 0]),
        (env, [0, 30]),
        (vca, [40, 0]),
        (out, [70, 0]),
    ] {
        d.p.node_mut(id).unwrap().at = Some(at);
    }
    d.c.focus = Some(osc);
    // Right to the amplifier, whose audio input suits an oscillator.
    d.keys(&[Key::Enter, Key::Enter, Key::Move(1, 0)]);
    assert_eq!((d.c.focus, d.c.at), (Some(vca), At::In(0)));
    d.key(Key::Enter);
    assert_eq!(d.p.cables, [wire(osc, 0, vca, 0)]);
    // From the envelope to the level input, which suits it better.
    d.keys(&[Key::Escape, Key::Escape, Key::Move(-1, 0), Key::Move(0, 1)]);
    assert_eq!(d.c.focus, Some(env));
    d.keys(&[Key::Enter, Key::Enter, Key::Move(1, 0)]);
    assert_eq!(d.c.focus, Some(vca));
    assert_eq!(d.c.at, At::In(1));
    // Tab goes round the inputs only.
    d.key(Key::Tab(1));
    assert_eq!(d.c.at, At::In(0));
    d.keys(&[Key::Tab(1), Key::Enter]);
    assert_eq!(d.p.cables[1], wire(env, 0, vca, 1));
    // Backwards from the output's input.
    d.keys(&[
        Key::Escape,
        Key::Escape,
        Key::Move(1, 0),
        Key::Tab(1),
        Key::Enter,
    ]);
    assert_eq!(d.c.wire.unwrap().end, End::In(out, 0));
    d.keys(&[Key::Move(-1, 0), Key::Enter]);
    assert_eq!(d.p.cables[2], wire(vca, 0, out, 0));
    assert!(d.p.active());
    // Turn the attack up, and put it back.
    d.c.focus_on(&d.p, env, At::Body);
    d.keys(&[Key::Tab(1), Key::Tab(1)]);
    assert_eq!(d.c.at, At::Knob(0));
    assert!(d.said.contains("Attack"), "{}", d.said);
    let old = d.p.node(env).unwrap().params[0];
    d.keys(&[Key::Adjust(1, false), Key::Adjust(1, true)]);
    assert!(d.p.node(env).unwrap().params[0] > old);
    d.key(Key::Reset);
    assert_eq!(d.p.node(env).unwrap().params[0], old);
    // Amounts change at a port, by tenths and hundredths.
    d.c.focus_on(&d.p, vca, At::In(1));
    d.keys(&[Key::Adjust(-1, false), Key::Adjust(-1, true)]);
    assert_eq!(d.p.cables[1].amount, 0.89);
    d.key(Key::NextCable);
    assert!(d.said.contains("ADSR Out to VCA Level"), "{}", d.said);
    d.key(Key::Delete);
    assert_eq!(d.p.cables.len(), 2);
    d.c.focus_on(&d.p, vca, At::In(0));
    d.key(Key::Unplug);
    assert_eq!(d.p.cables.len(), 1);
    // Tab passes every stop once and comes round.
    d.c.focus_on(&d.p, env, At::Body);
    let mut seen = vec![];
    for _ in 0..12 {
        seen.push(d.c.at);
        d.key(Key::Tab(1));
    }
    assert_eq!(d.c.at, At::Body);
    let want = [At::Body, At::In(0)].into_iter();
    let want = want.chain((0..7).map(At::Knob)).chain((0..3).map(At::Out));
    assert_eq!(seen, want.collect::<Vec<_>>());
}

#[test]
fn keys_choose_move_copy_and_remove_nodes() {
    let mut p = Patch::preset(6);
    settle(&mut p);
    let mut d = Desk::new(p.clone());
    d.keys(&[Key::Tab(1), Key::Extend(1, 0)]);
    assert_eq!(d.c.chosen.len(), 2);
    let ids = d.c.chosen.clone();
    d.key(Key::Nudge(2, -1));
    for n in &d.p.nodes {
        let old = p.node(n.id).unwrap().at.unwrap();
        let new = if ids.contains(&n.id) {
            [old[0] + 2, old[1] - 1]
        } else {
            old
        };
        assert_eq!(n.at.unwrap(), new);
    }
    d.keys(&[Key::Copy, Key::Paste]);
    assert_eq!(d.p.nodes.len(), 6);
    // Pasted nodes are chosen, so they can be moved at once.
    assert_eq!(d.c.chosen, [4, 5]);
    d.key(Key::Paste);
    let at = |id| d.p.node(id).unwrap().at.unwrap();
    assert_ne!(at(4), at(6));
    d.key(Key::Duplicate);
    assert_eq!(d.p.nodes.len(), 10);
    d.key(Key::Power);
    assert!(d.c.chosen.iter().all(|id| !d.p.node(*id).unwrap().on));
    d.key(Key::Power);
    d.key(Key::Delete);
    assert_eq!(d.p.nodes.len(), 8);
    d.keys(&[Key::All, Key::Cut]);
    assert!(d.p.nodes.is_empty() && d.p.cables.is_empty());
    // The same nodes in another patch, cables among them included.
    d.p = Patch::default();
    d.key(Key::Paste);
    assert_eq!((d.p.nodes.len(), d.p.cables.len()), (8, 3 + 1 + 1));
    assert!(d.p.enabled);
    // Every edit was one step, and going back brings each version back.
    let versions = d.past.len();
    assert_eq!(versions, 9);
    assert!(d.fails(Key::Unplug).contains("port"));
    d.c.chosen.clear();
    d.c.focus = None;
    for k in [
        Key::Delete,
        Key::Copy,
        Key::Power,
        Key::Duplicate,
        Key::Nudge(1, 0),
    ] {
        d.fails(k);
    }
    // Shift+Enter takes the focused node in and out.
    d.keys(&[Key::Tab(1), Key::Toggle]);
    assert_eq!(d.c.chosen.len(), 1);
    d.key(Key::Toggle);
    assert!(d.c.chosen.is_empty());
}

/// Every family can be seen and clicked, however low the canvas is, and the
/// line above the modules says what the marked one does.
#[test]
fn every_family_of_modules_is_in_reach() -> Result<()> {
    use crate::paint::marks::{self, Mark};
    let mut d = Desk::new(Patch::default());
    d.c.area.h = 250.;
    d.key(Key::Add);
    let at = |d: &Desk| d.c.popup.as_ref().map(|p| (p.family, p.side, p.shown())).unwrap();
    for n in 1..=Family::ALL.len() {
        d.key(Key::Family(1));
        let (family, side, shown) = at(&d);
        assert_eq!(family, Some(n - 1));
        assert!((side..side + shown).contains(&n), "{n} of {side}");
    }
    let a = d.c.popup.as_ref().unwrap().area;
    d.c.popup_wheel(a.x + 20., 20.);
    assert_eq!(at(&d).1, 0);
    d.c.popup_wheel(a.x + 20., -20.);
    let (_, side, shown) = at(&d);
    assert_eq!(side + shown, Family::ALL.len() + 1);
    let head = d.c.popup.as_ref().unwrap().head();
    for row in 0..shown {
        let y = a.y + head + (row as f32 + 0.5) * Popup::LINE;
        d.c.popup_press(a.x + 20., y);
        assert_eq!(at(&d).0, (side + row).checked_sub(1));
    }

    let mut app = stage()?;
    super::shell_tests::see(&mut app);
    app.patch_key(Key::Add, false)?;
    // Those with the most to say, and one that somebody looks for.
    let mut all = Kind::ALL.to_vec();
    all.sort_by_key(|k| std::cmp::Reverse(k.info().about.len()));
    for k in all.into_iter().take(8).chain([Kind::Saw]) {
        let p = app.patch.popup.as_mut().context("a list")?;
        p.text.clear();
        app.type_text(k.name())?;
        let p = app.patch.popup.as_ref().context("a list")?;
        let says = p.about().context("a module")?;
        let edge = p.area.x + p.area.w - 8.;
        marks::watch();
        super::shell_tests::see(&mut app);
        let fits = |m: &Mark| matches!(m, Mark::Text { text, ink, seen, .. } if text == says && ink.right <= seen.right.min(edge));
        assert!(marks::taken().iter().any(fits), "{says}");
    }

    // Each name stands there in full, at the small scales as well.
    app.patch.popup.as_mut().context("a list")?.text.clear();
    for scale in crate::studio::settings::SCALES.into_iter().filter(|s| (75..=150).contains(s)) {
        let scale = f32::from(scale) / 100.;
        let (w, h) = (1440f32, 900f32);
        let size = ((w * scale) as i32, (h * scale) as i32);
        let mut surface = skia_safe::surfaces::raster_n32_premul(size).context("a picture")?;
        surface.canvas().scale((scale, scale));
        let mut seen = vec![];
        for _ in 0..=Family::ALL.len() {
            app.patch_key(Key::Family(1), false)?;
            crate::paint::audit::begin();
            let mut d = crate::paint::Draw {
                canvas: surface.canvas(),
                fonts: &super::shell_tests::fonts(),
                hits: &mut vec![],
                sx: scale,
                sy: scale,
            };
            crate::workspace::draw(&mut d, &app.view(), w, h);
            seen.extend(crate::paint::audit::end().into_iter().map(|t| t.0));
        }
        for f in Family::ALL {
            assert!(seen.iter().any(|t| t == f.name()), "{scale}: {}", f.name());
        }
    }
    Ok(())
}
#[test]
fn lists_narrow_down_to_what_was_typed() {
    let mut d = Desk::new(Patch::default());
    d.key(Key::Add);
    let first = |d: &Desk| {
        let p = d.c.popup.as_ref().unwrap();
        p.row(p.pick).map(|r| r.label.clone())
    };
    let count = |d: &Desk| d.c.popup.as_ref().unwrap().rows.len();
    assert_eq!(count(&d), Kind::ALL.len());
    for (text, want) in [
        ("sine", "Sine"),
        ("ADSR", "ADSR"),
        ("phase s", "Phase sine"),
        ("mixer 8", "Mixer 8"),
        ("loop o", "Loop out"),
    ] {
        d.c.popup.as_mut().unwrap().text.clear();
        d.type_in(text);
        assert_eq!(first(&d).as_deref(), Some(want), "{text}");
    }
    // Families and descriptions are searched as well.
    d.c.popup.as_mut().unwrap().text.clear();
    d.type_in("maths");
    assert!(count(&d) >= 20);
    d.c.popup.as_mut().unwrap().text.clear();
    d.type_in("phaser");
    assert_eq!(first(&d).as_deref(), Some("Phaser"));
    d.type_in("zzz");
    assert_eq!(count(&d), 0);
    assert!(d.fails(Key::Accept(false)).contains("Nothing matches"));
    for _ in 0..4 {
        d.key(Key::Erase);
    }
    assert!(count(&d) > 0);
    // The marked line moves and stays in sight.
    d.c.popup.as_mut().unwrap().text.clear();
    d.type_in(" ");
    d.key(Key::Pick(40));
    let p = d.c.popup.as_ref().unwrap();
    assert!(p.pick == 40 && p.top <= 40 && p.top + p.shown() > 40);
    d.key(Key::Pick(-100));
    assert_eq!(d.c.popup.as_ref().unwrap().pick, 0);
    // A click takes a line; beside the list it closes.
    let (a, head) = d.c.popup.as_ref().map(|p| (p.area, p.head())).unwrap();
    assert!(d
        .c
        .popup_press(a.x + 180., a.y + head + Popup::LINE * 2.5));
    assert_eq!(d.c.popup.as_ref().unwrap().pick, 2);
    assert!(!d.c.popup_press(a.x + 180., a.y + 5.) && d.c.popup.is_some());
    d.c.popup_wheel(a.x + 180., -2.);
    assert_eq!(d.c.popup.as_ref().unwrap().top, 6);
    assert!(!d.c.popup_press(a.x - 5., a.y) && d.c.popup.is_none());

    // Loading replaces the patch, or adds to it. Addresses stay unused.
    d.p = Patch::preset(2);
    d.key(Key::Load);
    d.type_in("bell");
    d.key(Key::Accept(false));
    // Same modules under addresses that the old patch never had.
    let bell = Patch::preset(9);
    assert_eq!((d.p.nodes.len(), d.p.cables.len()), (14, bell.cables.len()));
    for (a, b) in d.p.nodes.iter().zip(&bell.nodes) {
        assert!(a.kind == b.kind && a.params == b.params && a.id == b.id + 9);
    }
    d.key(Key::Load);
    d.type_in("auto pan");
    d.key(Key::Accept(true));
    assert_eq!(d.p.nodes.len(), 14 + 4);
    assert!(d.p.nodes[14].id > 22 && d.c.chosen.len() == 4);
    // Names of nodes.
    let id = d.p.nodes[0].id;
    d.c.focus_on(&d.p, id, At::Body);
    d.key(Key::Rename);
    d.type_in("Clang");
    d.key(Key::Accept(false));
    assert_eq!(d.p.node(id).unwrap().title(), "Clang");
    d.keys(&[Key::Rename, Key::Erase, Key::Accept(false)]);
    assert_eq!(d.p.node(id).unwrap().title(), "Sine");
}

#[test]
fn settings_of_the_patch_and_macros_have_keys_too() {
    let mut d = Desk::new(Patch::preset(8));
    d.key(Key::Settings);
    assert_eq!(d.c.panel, Some(0));
    d.key(Key::Enter);
    assert!(!d.p.enabled);
    d.key(Key::Enter);
    d.keys(&[Key::Tab(1), Key::Adjust(1, false)]);
    assert_eq!(d.p.voices, 9);
    d.keys(&[Key::Move(0, 1), Key::Adjust(1, false)]);
    assert_eq!((d.p.stack, d.p.detune, d.p.spread), (2, 8., 0.5));
    for _ in 0..10 {
        d.key(Key::Adjust(1, false));
    }
    assert!(
        d.p.stack == 7 && d.said.contains("64"),
        "{} {}",
        d.p.stack,
        d.said
    );
    d.keys(&[Key::Move(0, 1), Key::Adjust(-1, false)]);
    d.keys(&[Key::Move(0, 1), Key::Adjust(1, false)]);
    d.keys(&[Key::Move(0, 1), Key::Adjust(1, false)]);
    d.keys(&[Key::Move(0, 1), Key::Adjust(1, false)]);
    let done = |d: &Desk| d.past.last().unwrap().0;
    assert!(d.p.legato && done(&d).contains("single voice"));
    d.keys(&[Key::Move(0, 1), Key::Adjust(1, false)]);
    let first = d.p.closers().next().map(|n| n.id);
    assert_eq!(
        (d.p.closer(), first.is_some()),
        (first, done(&d).contains("as soon"))
    );
    d.keys(&[Key::Move(0, 1), Key::Adjust(1, false)]);
    assert_eq!((d.p.detune, d.p.spread), (7., 0.55));
    assert_eq!((d.p.glide_ms, d.p.oversample), (10., 2));
    // The macro follows, and is the module's own setting.
    d.keys(&[Key::Move(0, 1), Key::Adjust(1, false)]);
    let id = macros(&d.p).next().unwrap().id;
    assert!((d.p.node(id).unwrap().params[0] - 0.5).abs() < 1e-6);
    assert!(d.said.contains("Brightness"));
    d.key(Key::Tab(1));
    assert_eq!(d.c.panel, Some(0));
    d.key(Key::Escape);
    assert_eq!(d.c.panel, None);
    // Its knob beside the canvas can be dragged as well.
    d.c.press_macro(&d.p, 0, 30., 300.);
    let out = d.c.motion(&d.p, 30., 270., NONE);
    assert_eq!(out, Outcome::Turn(id, 0, 0.7));
    let out = d.c.release(&d.p, 30., 270.).unwrap();
    d.take(out);
    assert!((d.p.node(id).unwrap().params[0] - 0.7).abs() < 1e-6);
    let mut p = d.p.clone();
    for k in 0..SETTINGS.len() {
        for d in [1, -1] {
            for _ in 0..70 {
                change_setting(&mut p, k, d);
                p.check().unwrap();
            }
            for own in crate::session::Rate::ALL {
                assert!(setting(&p, k, own).len() <= 12);
            }
        }
    }
}

#[test]
fn undone_nodes_leave_no_loose_ends() {
    let mut d = Desk::new(Patch::preset(8));
    let last = d.p.nodes.last().unwrap().id;
    d.c.focus_on(&d.p, last, At::In(0));
    d.key(Key::Enter);
    d.c.chosen = vec![0, last];
    d.c.cable = Some(*d.p.cables.last().unwrap());
    // As after undo, or on another track.
    d.c.tidy(&Patch::preset(6));
    assert_eq!((d.c.focus, d.c.at), (None, At::Body));
    assert!(d.c.wire.is_none() && d.c.cable.is_none());
    assert_eq!(d.c.chosen, [0]);
    d.c.focus = Some(0);
    d.c.at = At::Knob(6);
    d.c.tidy(&Patch::preset(6));
    assert_eq!(d.c.at, At::Body);
    // Escape gives up a drag where it began.
    let from = d.head(0);
    d.c.press(&d.p, from.0, from.1, NONE);
    d.c.motion(&d.p, from.0 + 90., from.1, NONE);
    assert!(d.c.shown(&d.p) != &d.p);
    d.key(Key::Escape);
    assert_eq!(d.c.shown(&d.p), &d.p);
    assert_eq!(d.c.release(&d.p, 0., 0.).unwrap(), Outcome::Nothing);
}

#[test]
fn canvas_keys_leave_transport_file_and_page_keys_alone() {
    let none = Mod::NOMOD;
    let (ctrl, shift, alt) = (Mod::LCTRLMOD, Mod::LSHIFTMOD, Mod::LALTMOD);
    for (k, m) in [
        (K::SPACE, none),
        (K::HOME, none),
        (K::R, none),
        (K::L, none),
        (K::S, none),
        (K::G, none),
        (K::NUM_1, none),
        (K::NUM_3, none),
        (K::F1, none),
        (K::F12, none),
        (K::S, ctrl),
        (K::E, ctrl),
        (K::Z, ctrl),
        (K::Z, ctrl | shift),
        (K::Y, ctrl),
        (K::N, ctrl),
        (K::I, ctrl),
        (K::B, ctrl),
        (K::F2, ctrl),
    ] {
        assert_eq!(patch_key(k, m, false), None, "{k} with {m:?}");
    }
    for (k, m, want) in [
        (K::LEFT, none, Key::Move(-1, 0)),
        (K::DOWN, shift, Key::Extend(0, 1)),
        (K::UP, ctrl, Key::Nudge(0, -1)),
        (K::RIGHT, ctrl | shift, Key::Nudge(4, 0)),
        (K::UP, alt, Key::Adjust(1, false)),
        (K::RIGHT, alt, Key::Adjust(1, false)),
        (K::DOWN, alt | shift, Key::Adjust(-1, true)),
        (K::TAB, shift, Key::Tab(-1)),
        (K::RETURN, none, Key::Enter),
        (K::RETURN, shift, Key::Toggle),
        (K::A, none, Key::Add),
        (K::INSERT, none, Key::Add),
        (K::A, ctrl, Key::All),
        (K::D, ctrl, Key::Duplicate),
        (K::P, shift, Key::Save),
        (K::NUM_0, none, Key::Reset),
        (K::PAGEDOWN, shift, Key::Pan(1, 0)),
        (K::ESCAPE, none, Key::Escape),
    ] {
        assert_eq!(patch_key(k, m, false), Some(want), "{k} with {m:?}");
    }
    // Letters are text while a list is open.
    for k in [K::A, K::P, K::SPACE, K::NUM_0, K::MINUS] {
        assert_eq!(patch_key(k, none, true), None);
    }
    assert_eq!(patch_key(K::LEFT, none, true), Some(Key::Family(-1)));
    assert_eq!(patch_key(K::DOWN, none, true), Some(Key::Pick(1)));
    assert_eq!(patch_key(K::RETURN, shift, true), Some(Key::Accept(true)));
}

#[test]
fn buttons_of_the_front_are_pressed_by_hand_and_by_key() {
    let mut d = Desk::new(Patch::default());
    for name in ["Toggle in", "Toggle out", "Toggle in", "Toggle out"] {
        d.key(Key::Fit);
        d.add(name);
    }
    let ids: Vec<u16> = d.p.nodes.iter().map(|n| n.id).collect();
    // The third and fourth have the number two, and nobody presses lamp five.
    d.p.nodes[2].params[1] = 2.;
    d.p.nodes[3].params[0] = 5.;
    let front: Vec<u16> = macros(&d.p).map(|n| n.id).collect();
    assert_eq!(front, [ids[0], ids[2], ids[3]]);
    // The first one shines with the lamp of its number.
    assert_eq!(lamp(&d.p, &d.p.nodes[0]), Some(1));
    assert_eq!(lamp(&d.p, &d.p.nodes[2]), Some(2));
    assert_eq!(lamp(&d.p, &d.p.nodes[3]), Some(3));
    let out = d.c.press_macro(&d.p, 1, 30., 300.);
    d.take(out);
    assert_eq!(d.p.node(ids[2]).unwrap().params[0], 1.);
    assert_eq!(d.past.last().unwrap().0, "Button pressed");
    // Nothing is held after it, so that moving away turns nothing.
    assert_eq!(d.c.motion(&d.p, 30., 200., NONE), Outcome::Nothing);
    // By keys: the settings of the whole patch, and up from the first to the
    // last ones.
    d.keys(&[Key::Escape, Key::Settings]);
    while d.c.panel != Some(SETTINGS.len()) {
        d.key(Key::Move(0, 1));
    }
    d.key(Key::Enter);
    assert_eq!(d.p.node(ids[0]).unwrap().params[0], 1.);
    d.keys(&[Key::Move(0, 1), Key::Enter]);
    assert_eq!(d.p.node(ids[2]).unwrap().params[0], 0.);
    assert_eq!(d.past.last().unwrap().0, "Button released");
    // A lamp cannot be pressed.
    let steps = d.past.len();
    d.keys(&[Key::Move(0, 1), Key::Enter]);
    assert_eq!(d.past.len(), steps);
    // Without anything playing, a button shows its own setting.
    assert!(lit(&d.c, &d.p, &d.p.nodes[0]) && !lit(&d.c, &d.p, &d.p.nodes[2]));
}

// ------------------------------------------------------- within a project

fn stage() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.action(Action::Tab(PAGE))?;
    a.hits = vec![Hit {
        action: Action::Patch(Part::Canvas),
        x: 0.,
        y: 0.,
        w: 1000.,
        h: 600.,
    }];
    a.patch_tick();
    a.patch_tick();
    assert!(a.patch_ready());
    Ok(a)
}
fn patch(a: &Studio) -> &Patch {
    a.patch_now().unwrap()
}
fn type_in(a: &mut Studio, k: Key, text: &str) -> Result<()> {
    a.patch_key(k, false)?;
    assert!(a.patch_typing() && a.typing());
    a.type_text(text)?;
    a.patch_key(Key::Accept(false), false)
}

#[test]
fn gestures_are_single_steps_of_the_project() -> Result<()> {
    let mut a = stage()?;
    type_in(&mut a, Key::Add, "saw")?;
    type_in(&mut a, Key::Add, "audio out")?;
    assert_eq!((patch(&a).nodes.len(), a.undo.len()), (2, 2));
    a.patch_key(Key::Fit, false)?;
    let at = |a: &Studio, end| {
        let p = patch(a);
        let q = Canvas::port(p, &places(p), end).unwrap();
        a.patch.screen(q.0, q.1)
    };
    // Through the same doors the window uses.
    let (from, to) = (at(&a, End::Out(0, 0)), at(&a, End::In(1, 0)));
    a.press(from.0, from.1)?;
    for i in 1..=8 {
        let t = i as f32 / 8.;
        a.motion(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
    }
    assert_eq!(a.undo.len(), 2, "a drag is no step yet");
    a.release()?;
    assert_eq!(patch(&a).cables, [wire(0, 0, 1, 0)]);
    assert!(patch(&a).active() && a.undo.len() == 3);
    a.action(Undo)?;
    assert!(patch(&a).cables.is_empty());
    a.action(Redo)?;
    // A knob.
    let k = shape(Kind::Saw).knobs[2];
    let q = places(patch(&a))[0];
    let from = a.patch.screen(
        q[0] as f32 * GRID + k.x + k.w / 2.,
        q[1] as f32 * GRID + k.y + 10.,
    );
    a.press(from.0, from.1)?;
    a.motion(from.0, from.1 - 20.);
    a.motion(from.0, from.1 - 45.);
    a.release()?;
    assert!((patch(&a).nodes[0].params[2] - 0.8).abs() < 1e-3);
    assert_eq!(a.undo.len(), 4);
    // Errors leave everything as it was.
    let kept = patch(&a).clone();
    let (from, to) = (at(&a, End::In(1, 0)), at(&a, End::In(0, 1)));
    a.press(from.0, from.1)?;
    a.motion(to.0, to.1);
    assert!(a.release().is_err());
    assert_eq!(patch(&a), &kept);
    assert!(a.patch.grab().is_none());
    // Undo goes all the way back.
    for _ in 0..4 {
        a.action(Undo)?;
    }
    assert_eq!(patch(&a), &Patch::default());
    assert!(!a.dirty());
    a.patch_key(Key::Fit, false)?;
    // Right-click on nothing opens the list of modules.
    a.secondary(500., 300.)?;
    assert!(a.patch_typing());
    a.patch_key(Key::Escape, false)?;
    a.press(500., 300.)?;
    a.release()?;
    a.press(501., 300.)?;
    a.release()?;
    assert!(a.patch_typing(), "a double click does, too");
    Ok(())
}

#[test]
fn places_and_new_settings_survive_the_project_file() -> Result<()> {
    let mut a = stage()?;
    type_in(&mut a, Key::Load, "drifting")?;
    a.patch_key(Key::Tab(1), false)?;
    a.patch_key(Key::Nudge(3, 2), false)?;
    type_in(&mut a, Key::Rename, "My wave")?;
    let p = patch(&a).clone();
    assert!(p.nodes.iter().all(|n| n.at.is_some()));
    assert!(p.stack == 2 && p.nodes.iter().any(|n| n.name == "My wave"));
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("patch.tcs");
    a.now.session.save(&path, false)?;
    let b = Studio::new(Some(&path))?;
    assert_eq!(patch(&b), &p);
    // Files of patches: no accident replaces one.
    let own = dir.path().join("Mine.json");
    store(&own, &p, false)?;
    assert!(store(&own, &p, false).is_err());
    store(&own, &p, true)?;
    assert_eq!(recall(&own)?, p);
    fs::write(&own, b"nonsense")?;
    assert!(recall(&own).is_err());
    for bad in ["../up", ".hidden", "a/b", "a\\b"] {
        assert!(file(bad).is_err());
    }
    Ok(())
}

#[test]
fn nodes_travel_between_tracks_and_clips_become_recordings() -> Result<()> {
    let mut a = stage()?;
    type_in(&mut a, Key::Load, "ladder")?;
    a.patch_key(Key::All, false)?;
    a.patch_key(Key::Copy, false)?;
    a.action(Select(1))?;
    a.patch_tick();
    assert!(patch(&a).nodes.is_empty() && a.patch.chosen.is_empty());
    a.patch_key(Key::Paste, false)?;
    assert_eq!(patch(&a).nodes.len(), 14);
    assert_eq!(patch(&a).cables.len(), Patch::preset(8).cables.len());
    // A Sample module takes the audio of a clip along.
    type_in(&mut a, Key::Add, "sample")?;
    let id = patch(&a).nodes.last().unwrap().id;
    assert_eq!(patch(&a).node(id).unwrap().kind, Kind::Sample);
    type_in(&mut a, Key::Record, "glass clip 1")?;
    let n = patch(&a).node(id).unwrap();
    let sample = n.sample.as_ref().unwrap();
    assert!((sample.seconds() - 2.).abs() < 0.01, "{}", sample.seconds());
    let steps = a.undo.len();
    type_in(&mut a, Key::Record, "no recording")?;
    assert!(patch(&a).node(id).unwrap().sample.is_none());
    assert!(a.undo.len() > steps);
    Ok(())
}

#[test]
fn a_patch_takes_a_whole_sampler_along() -> Result<()> {
    use crate::audio::instruments::{self, Zone};
    let dir = tempfile::tempdir()?;
    let pcm: Vec<f32> = (0..9600)
        .flat_map(|i| [i as f32 / 20000., -(i as f32) / 20000.])
        .collect();
    let mut a = stage()?;
    let media = session::bank::keep(&pcm)?;
    let mut sampler = instruments::Patch::new(instruments::Kind::Sampler);
    for (k, from) in [0u64, 4800].into_iter().enumerate() {
        let mut z = Zone::new(format!("Zone {k}"), 0, 9600, 60 + k as u8);
        (z.low, z.high) = (k as u8 * 64, 63 + k as u8 * 64);
        (z.start, z.end) = (from, from + 4800);
        sampler.zones.push(z);
    }
    let mut notes = session::Sequence::new(120, 1);
    notes.play_with(sampler);
    let t = session::sequence::instrument_track("Keys".into(), notes, 0, vec![media])?;
    a.now.session.tracks.push(t);
    type_in(&mut a, Key::Add, "sample")?;
    let id = patch(&a).nodes.last().unwrap().id;
    let steps = a.undo.len();
    type_in(&mut a, Key::Record, "whole sampler")?;
    assert_eq!(a.undo.len(), steps + 1);
    assert!(a.status.starts_with("2 zones"), "{}", a.status);
    let s = patch(&a).node(id).unwrap().sample.clone().unwrap();
    let zones = &s.zones().unwrap().zones;
    assert_eq!(zones.len(), 2);
    // Both read the same sound, which is there once.
    let kept = |k: usize| (zones[k].sample, zones[k].start, zones[k].end, zones[k].low);
    assert_eq!([kept(0), kept(1)], [(0, 0, 4800, 0), (0, 4800, 9600, 64)]);
    // It is kept with the project, and one step takes it back.
    let file = dir.path().join("whole.tcs");
    a.now.session.save(&file, false)?;
    let b = Studio::new(Some(&file))?;
    assert_eq!(patch(&b).node(id).unwrap().sample.as_ref(), Some(&s));
    a.action(Undo)?;
    assert!(patch(&a).node(id).unwrap().sample.is_none());
    Ok(())
}

#[test]
fn sidechains_choose_their_track_from_a_list() -> Result<()> {
    let mut a = stage()?;
    type_in(&mut a, Key::Add, "sidechain")?;
    a.patch_key(Key::Tab(1), false)?;
    assert_eq!(a.patch.at, At::Knob(0));
    assert!(a.patch_key(Key::Adjust(1, false), false).is_err());
    // The same list as for devices, with a search.
    a.patch_key(Key::Enter, false)?;
    assert_eq!(a.desk.palette.as_ref().unwrap().scope, crate::studio::lists::Scope::Sources);
    let enter = keymap::Chord::parse("Enter").unwrap();
    a.type_text("sub bass")?;
    a.key(enter, false)?;
    let id = a.now.session.tracks[2].lane.routing.id;
    assert!(id > 0);
    let from = |a: &Studio| patch(a).nodes[0].ear().map(|t| t.key);
    use crate::audio::routing::Key as From;
    assert_eq!(from(&a), Some(From::Track(id)));
    assert!(a.status.contains("Sub Bass"));
    // Both the identity and the setting were one step.
    a.action(Undo)?;
    assert_eq!(a.now.session.tracks[2].lane.routing.id, 0);
    assert_eq!(from(&a), None);
    a.action(Redo)?;
    // By pointer, and back to none. A patch may listen to its own track.
    a.patch_key(Key::Fit, false)?;
    let k = shape(Kind::Sidechain).knobs[0];
    let at = places(patch(&a))[0];
    let q = a.patch.screen(
        at[0] as f32 * GRID + k.x + 9.,
        at[1] as f32 * GRID + k.y + 9.,
    );
    a.press(q.0, q.1)?;
    a.release()?;
    let list = a.desk.palette.as_ref().context("No list")?;
    let own = list.rows.iter().find(|r| r.name == "Prism Arp");
    assert!(own.unwrap().about.contains("One block late"));
    a.type_text("nothing")?;
    a.key(enter, false)?;
    assert_eq!(from(&a), None);
    Ok(())
}

#[test]
fn the_list_of_controls_is_one_key_away() -> Result<()> {
    let mut a = stage()?;
    a.refresh_tools(900.);
    assert!(a.panel.tools.is_empty());
    assert_eq!(takes(&a, K::V, Mod::NOMOD), Some(Key::List));
    a.patch_key(Key::List, false)?;
    a.refresh_tools(900.);
    assert_eq!(a.panel.tools.len(), 16);
    // Only that key keeps its meaning there.
    assert_eq!(takes(&a, K::A, Mod::NOMOD), None);
    assert_eq!(takes(&a, K::V, Mod::NOMOD), Some(Key::List));
    a.patch_key(Key::List, false)?;
    assert!(a.patch_ready());
    // The dock grows with the canvas and gives the room back.
    let tall = a.dock_want();
    a.patch_key(Key::Full, false)?;
    assert!(tall == f32::MAX && a.dock_want() == f32::INFINITY);
    a.action(Action::Tab(Tab::Mixer))?;
    assert_eq!(a.dock_want(), 0.);
    assert!(takes(&a, K::A, Mod::NOMOD).is_none());
    Ok(())
}

/// Edits reach a running mix without starting it again.
#[test]
fn edits_are_heard_without_a_restart() -> Result<()> {
    let mut a = stage()?;
    a.live.desk = Some(vec![]);
    type_in(&mut a, Key::Load, "soft pad")?;
    a.action(Play)?;
    assert!(a.play.is_some());
    let heard = |a: &mut Studio, blocks: usize| {
        let mut peak = 0f32;
        for _ in 0..blocks {
            let desk = a.live.desk.as_mut().unwrap();
            assert_eq!(desk.len(), 1, "the output was opened again");
            let y = desk[0].play(512, Instant::now());
            peak = y.iter().fold(peak, |p, x| p.max(x.abs()));
        }
        peak
    };
    assert!(heard(&mut a, 40) > 0.01);
    a.patch_tick();
    heard(&mut a, 12);
    a.patch_tick();
    assert!(a.patch.traces.iter().any(Option::is_some));
    // A new module, a cable, a voice setting, off and on, and back again.
    type_in(&mut a, Key::Add, "crusher")?;
    a.patch_key(Key::Settings, false)?;
    a.patch_key(Key::Enter, false)?;
    assert!(!patch(&a).enabled);
    heard(&mut a, 20);
    a.patch_key(Key::Enter, false)?;
    a.patch_key(Key::Tab(1), false)?;
    a.patch_key(Key::Adjust(1, false), false)?;
    a.action(Undo)?;
    a.action(Undo)?;
    assert!(heard(&mut a, 40) > 0.01);
    // Moving a node changes nothing in the sound.
    a.patch_key(Key::Escape, false)?;
    a.patch_key(Key::Tab(1), false)?;
    a.patch_key(Key::Nudge(1, 1), false)?;
    assert!(heard(&mut a, 4) > 0.001);
    assert_eq!(
        a.live.base.as_ref().unwrap().tracks[0].lane.modular,
        *patch(&a)
    );
    a.action(Stop)?;
    Ok(())
}

// ------------------------------------------------------------- automation

fn press(a: &mut Studio, key: &str) -> Result<()> {
    let chord = keymap::Chord::parse(key).context("no such key")?;
    let held = |m| chord.mods & m != 0;
    a.modifiers(held(keymap::SHIFT), held(keymap::CTRL), held(keymap::ALT));
    let done = a.key(chord, false);
    a.modifiers(false, false, false);
    done
}
fn begin(a: &mut Studio) -> Result<audio::simulated::Output> {
    (a.looping, a.cursor) = (false, 0);
    let (p, out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.live.base = Some(a.now.session.clone());
    a.play = Some(p);
    out.settle();
    Ok(out)
}
fn run(a: &mut Studio, out: &mut audio::simulated::Output, blocks: usize) -> Result<()> {
    for _ in 0..blocks {
        out.play(512, Instant::now());
        a.tick()?;
    }
    Ok(())
}
/// The place of a knob on screen.
fn knob_at(a: &Studio, node: u16, i: usize) -> (f32, f32) {
    let p = patch(a);
    let at = p.index_of(node).unwrap();
    let k = shape(p.nodes[at].kind).knobs[i];
    let q = places(p)[at];
    a.patch.screen(
        q[0] as f32 * GRID + k.x + k.w / 2.,
        q[1] as f32 * GRID + k.y + 10.,
    )
}
fn address(a: &Studio, node: u16, param: u8) -> Param {
    let kind = patch(a).node(node).unwrap().kind;
    Param::Node { node, kind, param }
}
fn points(a: &Studio, param: &Param) -> Vec<auto::Point> {
    auto::points(&a.now.session, Owner::Track(0), param).unwrap_or_default()
}
/// A filter with a macro knob on a playing patch.
fn wired() -> Result<(Studio, u16, u16)> {
    let mut a = stage()?;
    type_in(&mut a, Key::Load, "ladder")?;
    type_in(&mut a, Key::Add, "macro")?;
    a.patch_tick();
    a.patch_key(Key::Fit, false)?;
    let find = |k| patch(&a).nodes.iter().find(|n| n.kind == k).unwrap().id;
    let (filter, knob) = (find(Kind::Ladder), find(Kind::Macro));
    Ok((a, filter, knob))
}

#[test]
fn a_hand_on_a_knob_of_the_canvas_writes_its_curve() -> Result<()> {
    for mode in [1, 2] {
        let (mut a, filter, knob) = wired()?;
        let mut out = begin(&mut a)?;
        a.envelope.mode = mode;
        run(&mut a, &mut out, 4)?;
        let before = patch(&a).clone();
        let cutoff = address(&a, filter, 0);
        let (x, y) = knob_at(&a, filter, 0);
        a.press(x, y)?;
        for k in 1..=10 {
            a.motion(x, y - k as f32 * 3.);
            run(&mut a, &mut out, 3)?;
        }
        // The knob on screen follows, the setting does not.
        let shown = a.patch.drawn(&before).node(filter).unwrap().params[0];
        assert!(shown > before.node(filter).unwrap().params[0] * 1.2);
        assert_eq!(patch(&a), &before);
        a.release()?;
        run(&mut a, &mut out, 4)?;
        assert_eq!(a.envelope_writing(), mode == 2);
        let written = points(&a, &cutoff);
        assert!(written.len() > 3, "{mode}: {written:?}");
        assert_eq!(patch(&a), &before);
        assert!(a.patch.grab().is_none() && a.patch.work.is_none());
        // Afterwards the knob stands where its curve is.
        a.patch_tick();
        let v = auto::value(&written, a.cursor).unwrap();
        let shown = a.patch.drawn(&before).node(filter).unwrap().params[0];
        let near = Kind::Ladder.info().params[0].norm(shown);
        assert!((near - v).abs() < 0.03, "{near} {v}");
        // The macro beside the canvas, and a key on the focused setting.
        let of = address(&a, knob, 0);
        a.hits.push(Hit {
            action: Action::Patch(Part::Macro(0)),
            x: 2000.,
            y: 0.,
            w: 100.,
            h: 100.,
        });
        a.press(2050., 90.)?;
        a.motion(2050., 60.);
        run(&mut a, &mut out, 3)?;
        a.release()?;
        assert!(!points(&a, &of).is_empty(), "{mode}");
        run(&mut a, &mut out, 60)?;
        (a.patch.focus, a.patch.at, a.patch.panel) = (Some(filter), At::Knob(1), None);
        press(&mut a, "Alt+Up")?;
        run(&mut a, &mut out, 2)?;
        assert!(!points(&a, &address(&a, filter, 1)).is_empty(), "{mode}");
        assert_eq!(patch(&a), &before);
        a.action(Play)?;
    }
    Ok(())
}

#[test]
fn settings_of_the_canvas_lead_to_their_curves() -> Result<()> {
    let (mut a, filter, knob) = wired()?;
    let cutoff = address(&a, filter, 0);
    // By key, from the setting with the focus.
    (a.patch.focus, a.patch.at) = (Some(filter), At::Knob(0));
    press(&mut a, "Shift+A")?;
    assert_eq!((a.tab, &a.envelope.param), (Tab::Tools(10), &cutoff));
    assert!(auto::points(&a.now.session, Owner::Track(0), &cutoff).is_some());
    // By pointer, with Alt and with Ctrl.
    for (ctrl, i) in [(false, 1usize), (true, 2)] {
        a.action(Action::Tab(PAGE))?;
        a.patch_tick();
        let (x, y) = knob_at(&a, filter, i);
        a.modifiers(false, ctrl, !ctrl);
        a.press(x, y)?;
        a.release()?;
        a.modifiers(false, false, false);
        assert_eq!(a.envelope.param, address(&a, filter, i as u8));
        assert_eq!(a.tab, Tab::Tools(10));
    }
    // A macro knob beside the canvas.
    a.action(Action::Tab(PAGE))?;
    a.patch_tick();
    a.hits.push(Hit {
        action: Action::Patch(Part::Macro(0)),
        x: 2000.,
        y: 0.,
        w: 100.,
        h: 100.,
    });
    a.modifiers(false, false, true);
    a.press(2050., 50.)?;
    a.modifiers(false, false, false);
    assert_eq!(a.envelope.param, address(&a, knob, 0));
    // Without a setting under the focus the key offers every parameter, and A
    // still adds a module.
    a.action(Action::Tab(PAGE))?;
    a.patch.at = At::Body;
    a.patch.panel = None;
    press(&mut a, "Shift+A")?;
    assert!(a.tab == Tab::Tools(10) && a.typing());
    press(&mut a, "Esc")?;
    a.action(Action::Tab(PAGE))?;
    press(&mut a, "A")?;
    assert!(a.patch_typing());
    press(&mut a, "Esc")?;
    // What wires the patch says that it cannot move, and stays an edit.
    type_in(&mut a, Key::Add, "loop in")?;
    let id = a.patch.focus.unwrap();
    let kind = patch(&a).node(id).unwrap().kind;
    assert!(kind.settled(0));
    a.patch.at = At::Knob(0);
    let why = press(&mut a, "Shift+A").unwrap_err().to_string();
    assert!(why.contains("cannot move while playing"), "{why}");
    Ok(())
}

/// The palette reaches the canvas from any page, and says what is missing.
#[test]
fn canvas_actions_run_from_the_palette() -> Result<()> {
    let (mut a, _, _) = wired()?;
    let voices = patch(&a).voices;
    let run = |a: &mut Studio, id: &str| a.perform(commands::index(id));
    run(&mut a, "patch.set.voices")?;
    assert_eq!(patch(&a).voices, voices + 1);
    run(&mut a, "patch.set.voices.lower")?;
    run(&mut a, "patch.all")?;
    assert_eq!(a.patch.chosen.len(), patch(&a).nodes.len());
    let count = patch(&a).nodes.len();
    run(&mut a, "patch.duplicate")?;
    assert_eq!(patch(&a).nodes.len(), count * 2);
    run(&mut a, "patch.list")?;
    assert!(!a.patch_ready());
    run(&mut a, "patch.canvas")?;
    assert!(a.patch_ready());
    run(&mut a, "help.patch")?;
    assert!(a.patch.help);
    // A changed key works at once.
    let i = commands::index("patch.fit");
    let chord = keymap::Chord::parse("Ctrl+Alt+F").unwrap();
    a.desk.map.bind(i, chord, false, keymap::Clash::Ask)?;
    a.patch.help = false;
    a.patch.view.zoom = 3.;
    press(&mut a, "Ctrl+Alt+F")?;
    assert!(a.patch.view.zoom <= 1.);
    Ok(())
}
