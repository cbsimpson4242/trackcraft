// SPDX-License-Identifier: GPL-3.0-or-later
//! From contacts to gestures. Whoever shows the interface says what is under a
//! contact when it comes down, its `Claim`, and that stays so until it lifts:
//! a control follows its own finger and leaves the others alone, while the
//! fingers on one surface make taps, drags, pans and pinches together.
//!
//! Lengths are in millimetres of glass and times in thousandths of a second.
use super::{pen::Pen, Contact, Density, Id, Kind, Phase};
use std::time::Duration;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
/// A finger that moves less than this has not moved, nor has a pen.
pub const SLOP: f32 = 2.2;
pub const SLOP_PEN: f32 = 0.6;
/// A contact that stays so long is a long press.
pub const LONG: Duration = ms(480);
/// The second tap of two comes so soon, and so near to the first.
pub const TWICE: Duration = ms(330);
pub const TWICE_NEAR: f32 = 7.;
/// A second finger that comes down so soon after a drag began means both.
pub const JOIN: Duration = ms(180);
/// Two fingers have to part or close by this much before they zoom.
pub const SPREAD: f32 = 2.5;
/// Two fingers tell their places one after the other, but within this time if
/// both have moved. One that is silent for longer rests.
const TOGETHER: Duration = ms(4);
const SILENT: Duration = ms(30);
/// Fingers closer than this in one direction say nothing about it.
pub const ABREAST: f32 = 13.;
/// Least speed of a flick, in millimetres a second, and of one with one finger
/// where that would draw or select.
pub const FLICK: f32 = 55.;
pub const THROW: f32 = 160.;
/// Fingers on keys for the other hand count beside a pen from this far away.
pub const ASIDE: f32 = 60.;
/// Movement of the last moments gives the speed of a flick.
const RECENT: Duration = ms(90);

/// What one finger does on a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum One {
    /// It uses the tool, after so long, so that a second finger may join.
    Use(Duration),
    /// It moves what is on show, as in a list.
    Scroll,
}
/// What is under a contact when it comes down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Claim {
    /// Nothing that answers to a finger.
    Nothing,
    /// A control of its own, which gets every movement.
    Control,
    /// The same for keys that belong to the hand without the pen.
    Aside,
    /// Fingers on the same surface belong together.
    Surface(u32, One),
}
/// Two fingers on a surface, against where they were at first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinch {
    /// Between the fingers, at first and now.
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// How much wider and higher things are than at first. One until the
    /// fingers have parted far enough to mean it.
    pub wider: f32,
    pub higher: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// Every movement of a contact on a control of its own.
    Hold(Contact),
    /// The first or second tap at one place, of a finger or a pen.
    Tap { at: (f32, f32), count: u8, contact: Contact },
    /// A contact stayed where it is. What it does from there on follows as
    /// `Slide`, and `Settle` once it lifts.
    Long(Contact),
    Slide(Contact),
    Settle(Contact),
    /// One finger draws, moves or frames, from where it came down.
    Begin { from: Contact, now: Contact },
    Draw(Contact),
    End(Contact),
    /// It was the first finger of two, or was taken away.
    Undo(Id),
    /// Two fingers, or one in a list, move what is on show.
    Grasp { surface: u32, at: (f32, f32) },
    Pan { surface: u32, pinch: Pinch },
    /// They let go at this speed, in units a second. Zero if they rested.
    Drop { surface: u32, at: (f32, f32), speed: (f32, f32) },
    /// The pen moves above the glass.
    Hover(Contact),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Held,
    Aside,
    /// On a surface, and it is not clear yet what for.
    Waits(u32, One),
    /// The same, but it has moved.
    Leaves(u32, One),
    Draws(u32),
    Pressed,
    Pans(u32),
    /// Left over from two that moved the view. A new finger may join it.
    Rests(u32),
    /// It counts for nothing until it lifts.
    Spent,
}
#[derive(Clone, Debug)]
struct Touch {
    first: Contact,
    last: Contact,
    role: Role,
    /// When it began to draw.
    drew: Duration,
    /// Where it has been in the last moments.
    trail: Vec<(Duration, f32, f32)>,
}
impl Touch {
    fn moved(&self) -> f32 {
        let (a, b) = (&self.first, &self.last);
        (a.x - b.x).hypot(a.y - b.y)
    }
    fn follow(&mut self, c: &Contact) {
        self.last = *c;
        self.trail.push((c.at, c.x, c.y));
        let old = |t: Duration| c.at.saturating_sub(t) > RECENT;
        while self.trail.len() > 2 && old(self.trail[1].0) {
            self.trail.remove(0);
        }
    }
    /// Units in a second, from the last moments before `now`.
    fn speed(&self, now: Duration) -> (f32, f32) {
        let from = self.trail.iter().find(|t| now.saturating_sub(t.0) <= RECENT);
        let Some(&(t, x, y)) = from else { return (0., 0.) };
        let gone = now.saturating_sub(t).as_secs_f32();
        if gone < 0.004 {
            return (0., 0.);
        }
        ((self.last.x - x) / gone, (self.last.y - y) / gone)
    }
}
#[derive(Clone, Copy, Debug)]
struct Pair {
    surface: u32,
    fingers: (Id, Option<Id>),
    from: (f32, f32),
    apart: (f32, f32),
    /// The fingers have parted or closed enough for a zoom.
    zooms: bool,
}

/// All contacts of one window.
#[derive(Default)]
pub struct Gestures {
    pub density: Density,
    pub pen: Pen,
    touches: Vec<Touch>,
    pair: Option<Pair>,
    tapped: Option<(Duration, (f32, f32), Kind)>,
}

impl Gestures {
    #[cfg(test)]
    pub fn on(density: Density) -> Self {
        Self {
            density,
            ..Self::default()
        }
    }
    /// Contacts on the glass, whatever they do.
    pub fn count(&self) -> usize {
        self.touches.len()
    }
    /// The next moment at which something happens without a contact moving.
    #[cfg(test)]
    pub fn due(&self) -> Option<Duration> {
        let wait = |t: &Touch| match t.role {
            Role::Waits(..) => Some(t.first.at + LONG),
            Role::Leaves(_, One::Use(lead)) => Some(t.first.at + lead),
            _ => None,
        };
        self.touches.iter().filter_map(wait).min()
    }
    fn at(&self, id: Id) -> Option<usize> {
        self.touches.iter().position(|t| t.first.id == id)
    }
    /// One contact has changed. `claim` is asked once, when it comes down.
    pub fn feed(&mut self, c: Contact, claim: impl FnOnce(&Contact) -> Claim) -> Vec<Gesture> {
        let mut out = self.tick(c.at);
        let near = self.pen.near(c.at);
        self.pen.follow(&c);
        if c.kind.pen() && !near {
            self.palms(&mut out);
        }
        match c.phase {
            Phase::Down => self.down(c, near, claim, &mut out),
            Phase::Move => self.moved(c, &mut out),
            Phase::Up => self.up(c, &mut out),
            Phase::Cancel => self.cancel(c, &mut out),
            Phase::Hover => out.push(Gesture::Hover(c)),
            Phase::Away => {}
        }
        out
    }
    /// A pen has come near: fingers on surfaces were the hand that holds it.
    /// Those that hold a control go on.
    fn palms(&mut self, out: &mut Vec<Gesture>) {
        let (mut undone, mut paired) = (vec![], false);
        for t in &mut self.touches {
            match t.role {
                _ if t.first.kind.pen() => continue,
                Role::Held | Role::Aside | Role::Spent => continue,
                Role::Draws(_) => undone.push(t.first.id),
                Role::Pressed => undone.push(t.first.id),
                Role::Pans(_) => paired = true,
                _ => {}
            }
            t.role = Role::Spent;
        }
        out.extend(undone.into_iter().map(Gesture::Undo));
        if let Some(p) = self.pair.take_if(|_| paired) {
            out.push(Gesture::Drop {
                surface: p.surface,
                at: p.from,
                speed: (0., 0.),
            });
        }
    }
    fn down(
        &mut self,
        c: Contact,
        near: bool,
        claim: impl FnOnce(&Contact) -> Claim,
        out: &mut Vec<Gesture>,
    ) {
        if self.at(c.id).is_some() {
            // Its end was lost.
            self.cancel(c, out);
        }
        let claimed = claim(&c);
        let hand = c.kind == Kind::Finger && near;
        let far = self.pen.seen.is_none_or(|p| {
            (p.x - c.x).hypot(p.y - c.y) >= self.density.mm(ASIDE)
        });
        let role = match claimed {
            Claim::Aside if !hand || far => Role::Aside,
            _ if hand => Role::Spent,
            Claim::Control | Claim::Aside => Role::Held,
            Claim::Surface(s, one) => Role::Waits(s, one),
            Claim::Nothing => Role::Spent,
        };
        let mut t = Touch {
            first: c,
            last: c,
            role,
            drew: c.at,
            trail: vec![(c.at, c.x, c.y)],
        };
        if matches!(role, Role::Held | Role::Aside) {
            out.push(Gesture::Hold(c));
        }
        if let Role::Waits(s, _) = role {
            if let Some(n) = self.partner(s, &c) {
                t.role = Role::Pans(s);
                self.touches.push(t);
                self.join(n, s, out);
                return;
            }
            let busy = |t: &Touch| {
                matches!(t.role, Role::Draws(q) | Role::Pans(q) | Role::Leaves(q, _) if q == s)
                    || t.role == Role::Pressed
            };
            if self.touches.iter().any(busy) {
                // One hand is at work here, and this finger is too late.
                t.role = Role::Spent;
            }
        }
        self.touches.push(t);
    }
    /// A finger on this surface that a second one can join.
    fn partner(&self, surface: u32, c: &Contact) -> Option<usize> {
        if c.kind.pen() || self.pair.is_some_and(|p| p.fingers.1.is_some()) {
            return None;
        }
        self.touches.iter().position(|t| {
            !t.first.kind.pen()
                && match t.role {
                    Role::Waits(s, _) | Role::Leaves(s, _) | Role::Rests(s) | Role::Pans(s) => {
                        s == surface
                    }
                    Role::Draws(s) => s == surface && c.at.saturating_sub(t.drew) < JOIN,
                    _ => false,
                }
        })
    }
    /// The finger that came last and the one at `n` move the view together.
    fn join(&mut self, n: usize, surface: u32, out: &mut Vec<Gesture>) {
        if let Role::Draws(_) = self.touches[n].role {
            out.push(Gesture::Undo(self.touches[n].first.id));
        }
        self.touches[n].role = Role::Pans(surface);
        self.tapped = None;
        let last = self.touches.len() - 1;
        let (a, b) = (&self.touches[n].last, &self.touches[last].last);
        let from = ((a.x + b.x) / 2., (a.y + b.y) / 2.);
        if self.pair.is_some() {
            // One finger has moved the view so far.
            out.push(Gesture::Drop {
                surface,
                at: from,
                speed: (0., 0.),
            });
        }
        self.pair = Some(Pair {
            surface,
            fingers: (a.id, Some(b.id)),
            from,
            apart: (b.x - a.x, b.y - a.y),
            zooms: false,
        });
        out.push(Gesture::Grasp { surface, at: from });
    }
    fn slop(&self, kind: Kind) -> f32 {
        self.density.mm(if kind.pen() { SLOP_PEN } else { SLOP })
    }
    fn moved(&mut self, c: Contact, out: &mut Vec<Gesture>) {
        let slop = self.slop(c.kind);
        let Some(n) = self.at(c.id) else { return };
        let t = &mut self.touches[n];
        let c = Contact {
            // What it came down with stays: a pen does not turn round halfway.
            kind: t.first.kind,
            ..c
        };
        t.follow(&c);
        match t.role {
            Role::Held | Role::Aside => out.push(Gesture::Hold(c)),
            Role::Draws(_) => out.push(Gesture::Draw(c)),
            Role::Pressed => out.push(Gesture::Slide(c)),
            Role::Waits(s, one) if t.moved() >= slop => {
                t.role = Role::Leaves(s, one);
                self.leave(n, c.at, out);
            }
            Role::Leaves(..) => self.leave(n, c.at, out),
            Role::Pans(_) => self.pan(c.at, out),
            Role::Waits(..) | Role::Rests(_) | Role::Spent => {}
        }
    }
    /// A finger that has moved begins to draw as soon as it may, or scrolls.
    fn leave(&mut self, n: usize, now: Duration, out: &mut Vec<Gesture>) {
        let t = &mut self.touches[n];
        let Role::Leaves(surface, one) = t.role else {
            return;
        };
        match one {
            One::Use(lead) if now.saturating_sub(t.first.at) >= lead => {
                t.role = Role::Draws(surface);
                t.drew = now;
                out.push(Gesture::Begin {
                    from: t.first,
                    now: t.last,
                });
            }
            One::Use(_) => {}
            One::Scroll => {
                t.role = Role::Pans(surface);
                let from = (t.first.x, t.first.y);
                self.pair = Some(Pair {
                    surface,
                    fingers: (t.first.id, None),
                    from,
                    apart: (0., 0.),
                    zooms: false,
                });
                out.push(Gesture::Grasp { surface, at: from });
                self.pan(now, out);
            }
        }
    }
    fn pan(&mut self, at: Duration, out: &mut Vec<Gesture>) {
        let Some(mut p) = self.pair else { return };
        let (mut both, now) = (true, at);
        let mut place = |id: Id| {
            let t = self.touches.iter().find(|t| t.first.id == id)?;
            let ago = now.saturating_sub(t.last.at);
            both &= ago <= TOGETHER || ago >= SILENT;
            Some((t.last.x, t.last.y))
        };
        let Some(a) = place(p.fingers.0) else { return };
        let b = p.fingers.1.and_then(&mut place).unwrap_or(a);
        let to = ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
        let (mut wider, mut higher) = (1., 1.);
        if p.fingers.1.is_some() {
            let now = (b.0 - a.0, b.1 - a.1);
            let change = now.0.hypot(now.1) - p.apart.0.hypot(p.apart.1);
            if !p.zooms && both && change.abs() >= self.density.mm(SPREAD) {
                // It begins from here, so that nothing leaps.
                p.zooms = true;
                p.apart = now;
            }
            if p.zooms {
                let least = self.density.mm(ABREAST);
                let share = |now: f32, was: f32| now.abs().max(least) / was.abs().max(least);
                wider = share(now.0, p.apart.0);
                higher = share(now.1, p.apart.1);
            }
        }
        self.pair = Some(p);
        out.push(Gesture::Pan {
            surface: p.surface,
            pinch: Pinch {
                from: p.from,
                to,
                wider,
                higher,
            },
        });
    }
    fn up(&mut self, c: Contact, out: &mut Vec<Gesture>) {
        let slop = self.slop(c.kind);
        let Some(n) = self.at(c.id) else { return };
        let mut t = self.touches.remove(n);
        let c = Contact {
            kind: t.first.kind,
            ..c
        };
        // Lifting is no movement, but where it is known better it counts.
        if (c.x, c.y) != (t.last.x, t.last.y) {
            t.follow(&c);
            if matches!(t.role, Role::Draws(_)) {
                out.push(Gesture::Draw(c));
            }
        }
        match t.role {
            Role::Held | Role::Aside => out.push(Gesture::Hold(c)),
            Role::Draws(_) => out.push(Gesture::End(c)),
            Role::Pressed => out.push(Gesture::Settle(c)),
            Role::Waits(..) if t.moved() < slop => self.tap(&t, c, out),
            Role::Waits(s, one) | Role::Leaves(s, one) => self.throw(&t, s, one, c, out),
            Role::Pans(s) => self.let_go(&t, s, c, out),
            Role::Rests(_) | Role::Spent => {}
        }
    }
    fn tap(&mut self, t: &Touch, c: Contact, out: &mut Vec<Gesture>) {
        let at = (t.first.x, t.first.y);
        let near = self.density.mm(TWICE_NEAR);
        let second = self.tapped.take().is_some_and(|(when, p, kind)| {
            let soon = t.first.at.saturating_sub(when) <= TWICE;
            soon && kind == c.kind && (p.0 - at.0).hypot(p.1 - at.1) <= near
        });
        if !second {
            self.tapped = Some((c.at, at, c.kind));
        }
        out.push(Gesture::Tap {
            at,
            count: if second { 2 } else { 1 },
            contact: t.first,
        });
    }
    /// A finger left before it could draw: a flick moves the view, anything
    /// slower was a short stroke.
    fn throw(&mut self, t: &Touch, s: u32, one: One, c: Contact, out: &mut Vec<Gesture>) {
        let speed = t.speed(c.at);
        let from = (t.first.x, t.first.y);
        let fast = speed.0.hypot(speed.1) >= self.density.mm(THROW);
        let lead = !matches!(one, One::Use(Duration::ZERO));
        if one == One::Scroll || fast && lead && !c.kind.pen() {
            out.push(Gesture::Grasp { surface: s, at: from });
            let to = (t.last.x, t.last.y);
            out.push(Gesture::Pan {
                surface: s,
                pinch: Pinch {
                    from,
                    to,
                    wider: 1.,
                    higher: 1.,
                },
            });
            out.push(Gesture::Drop {
                surface: s,
                at: to,
                speed,
            });
            return;
        }
        out.push(Gesture::Begin {
            from: t.first,
            now: t.last,
        });
        out.push(Gesture::End(c));
    }
    fn let_go(&mut self, t: &Touch, surface: u32, c: Contact, out: &mut Vec<Gesture>) {
        let Some(p) = self.pair.take() else { return };
        let mut speed = t.speed(c.at);
        let mut at = (t.last.x, t.last.y);
        let other = match p.fingers.1 {
            Some(b) if b == t.first.id => Some(p.fingers.0),
            b => b,
        };
        if let Some(o) = other.and_then(|id| self.at(id)) {
            let o = &mut self.touches[o];
            // Both have to move for the view to run on.
            let own = o.speed(c.at);
            speed = ((speed.0 + own.0) / 2., (speed.1 + own.1) / 2.);
            at = ((at.0 + o.last.x) / 2., (at.1 + o.last.y) / 2.);
            o.role = Role::Rests(surface);
        }
        out.push(Gesture::Drop { surface, at, speed });
    }
    fn cancel(&mut self, c: Contact, out: &mut Vec<Gesture>) {
        let Some(n) = self.at(c.id) else { return };
        let t = self.touches.remove(n);
        match t.role {
            Role::Held | Role::Aside => out.push(Gesture::Hold(Contact {
                phase: Phase::Cancel,
                ..t.last
            })),
            Role::Draws(_) | Role::Pressed => out.push(Gesture::Undo(c.id)),
            Role::Pans(s) => {
                self.let_go(&t, s, c, out);
                if let Some(Gesture::Drop { speed, .. }) = out.last_mut() {
                    *speed = (0., 0.);
                }
            }
            _ => {}
        }
    }
    /// Time goes on. Long presses come from here.
    pub fn tick(&mut self, now: Duration) -> Vec<Gesture> {
        let mut out = vec![];
        for n in 0..self.touches.len() {
            let t = &mut self.touches[n];
            let gone = now.saturating_sub(t.first.at);
            match t.role {
                Role::Waits(..) if gone >= LONG => {
                    t.role = Role::Pressed;
                    self.tapped = None;
                    out.push(Gesture::Long(t.last));
                }
                Role::Leaves(..) => self.leave(n, now, &mut out),
                _ => {}
            }
        }
        out
    }
    /// The window is gone or shows something else: every contact ends without
    /// having done anything more.
    pub fn clear(&mut self) -> Vec<Gesture> {
        let mut out = vec![];
        while let Some(t) = self.touches.first() {
            let c = Contact {
                phase: Phase::Cancel,
                ..t.last
            };
            self.cancel(c, &mut out);
        }
        self.pair = None;
        out
    }
}
