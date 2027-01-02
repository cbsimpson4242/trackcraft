// SPDX-License-Identifier: GPL-3.0-or-later
//! Controls that fingers hold, each for itself: faders, pans, sends and knobs,
//! points of a graph, and slots of the launcher. Movement counts from where a
//! finger came down, so nothing leaps to it. Everything that is moved while a
//! finger is down is one step to undo, and while curves are written each
//! movement is written at the frame that was heard when it was made.
use super::*;
use crate::audio::automation::{self as auto, Owner, Param};
use launch::Part as Slot;

/// Movement below this is the finger settling, in millimetres.
const SETTLES: f32 = 0.7;
/// Beside the control by more than this makes the movement finer.
const BESIDE: f32 = 12.;
/// A second finger on the control makes it so much finer.
const FINE: f32 = 0.15;
/// Least way from one end to the other.
const TRAVEL: f32 = 24.;
/// The same for a knob, which is much smaller than the way of the finger.
const TURN: f32 = 42.;
/// How much of a turn takes a knob from one end to the other, and how near to
/// its middle a finger says nothing about the direction.
const ROUND: f32 = 300.;
const MIDDLE: f32 = 2.5;
/// How often buses and sends follow the hand while they are heard.
const FOLLOW: Duration = Duration::from_millis(120);

/// How the way of a finger becomes a value.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Up(f32),
    Across(f32),
    /// Around this place.
    Round(f32, f32),
}
#[derive(Clone, Debug, PartialEq)]
enum Held {
    /// A parameter, or the master without one, with its value by now.
    Turn {
        action: Action,
        aim: Option<(Owner, Param)>,
        value: f32,
        way: Way,
    },
    /// Beside the finger that turns this.
    Fine(Action),
    /// Launches when it is let go. Moved away, one finger carries the slot and
    /// several scroll.
    Slot(Slot),
    Scroll,
    /// Plays for as long as it is held.
    Gate(usize, usize),
    /// The finger is the pointer from the moment it comes down.
    Pointer,
    /// It holds a point on the graph of a device, or a pad of a patch.
    Point(device::Point),
    Pad(u16),
    /// It holds a modifier key for the other fingers.
    Mod(held::Mod),
    /// It holds a tool for them.
    Hand,
    /// It chooses in the ring that it has opened.
    Ring,
    /// It plays a note.
    Key(super::board::Play),
}
#[derive(Clone, Debug)]
struct Grip {
    id: Id,
    hit: Hit,
    held: Held,
    first: Contact,
    last: Contact,
    moved: bool,
    off: (f32, f32),
}
#[derive(Default)]
pub(super) struct Grips {
    all: Vec<Grip>,
    /// The state of the project that the fingers have made so far.
    step: Option<u64>,
    /// The last tap on a control: a second one puts it back.
    tapped: Option<(Duration, Action)>,
    heard: Option<Instant>,
    /// The project before the points of a device were moved.
    base: Option<Revision>,
}
impl Grips {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
    /// No finger holds anything but modifiers.
    pub fn rests(&self) -> bool {
        self.all.iter().all(|g| matches!(g.held, Held::Mod(_) | Held::Hand))
    }
    /// Fingers that play a note.
    pub fn plays(&self) -> impl Iterator<Item = (super::board::Play, Contact)> + '_ {
        self.all.iter().filter_map(|g| match g.held {
            Held::Key(p) => Some((p, g.last)),
            _ => None,
        })
    }
}

impl Studio {
    /// What fingers move joins the step that they have begun.
    pub(in crate::studio) fn touch_joins(&self) -> bool {
        self.touch.grips.step == Some(self.now.id)
    }
    /// The way of a control that can be turned by a finger.
    fn grip_way(&self, h: &Hit) -> Option<Way> {
        // In a low window the faders of the mixer are wider than high.
        let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
        let strip = |s: &Hit| {
            let on = matches!(s.action, Strip(mixer::Part::Select(_) | mixer::Part::Master));
            on && (s.x..s.x + s.w).contains(&x) && (s.y..s.y + s.h).contains(&y)
        };
        let (w, tall) = (h.w, h.h > h.w * 1.3 || self.hits.iter().any(strip));
        let least = self.touch.mm(TRAVEL);
        let knob = || match self.prefs.set.turn {
            settings::Turn::Straight => Way::Up(self.touch.mm(TURN)),
            settings::Turn::Round => Way::Round(h.x + h.w / 2., h.y + h.h / 2.),
        };
        match h.action {
            Volume(_) | Master | Strip(mixer::Part::Volume(_)) if tall => {
                Some(Way::Up((h.h - 24.).max(least)))
            }
            Master => Some(knob()),
            Volume(_) if w < h.h * 2. => Some(knob()),
            Volume(_) | Pan(_) => Some(Way::Across(w.max(least))),
            Strip(
                mixer::Part::Volume(_)
                | mixer::Part::Pan(_)
                | mixer::Part::Send(..)
                | mixer::Part::Knob(..)
                | mixer::Part::Desk(_),
            ) => Some(Way::Across(w.max(least))),
            Amount(_) | Feedback(_) | Mix(_) => Some(knob()),
            Action::Patch(patch::Part::Macro(_)) => Some(knob()),
            Tool(_) => Some(Way::Across(w.max(least))),
            _ => None,
        }
    }
    /// Whether a finger holds this instead of clicking or dragging it.
    pub(super) fn touch_grips(&self, hit: &Hit) -> bool {
        if let Action::Piano(piano::Part::Keys) | Action::Touch(Part::Board | Part::Mod(_)) = hit.action {
            return true;
        }
        if let Action::Hand(tools::Part::Pick(..)) = hit.action {
            return !self.commenting();
        }
        let mods = self.midi.roll.mods;
        let other = mods.ctrl || mods.alt || self.sway.assign || self.commenting();
        if other && !matches!(hit.action, Grid(_)) {
            return false;
        }
        match hit.action {
            Grid(Slot::Cell(..) | Slot::Play(..) | Slot::Scene(_) | Slot::Group(..)) => true,
            Grid(Slot::Rail(..)) => true,
            Device(device::Part::Handle(_)) => true,
            Roll(roll::Part::Keys | roll::Part::TimeBar | roll::Part::PitchBar)
            | Wave(clip::Part::Bar)
            | Action::Event(events::Part::Bar)
            | Grid(Slot::Across | Slot::Down)
            | Strip(mixer::Part::Bar)
            | Action::Hand(tools::Part::Strip) => true,
            Master => self.grip_way(hit).is_some(),
            a => self.grip_way(hit).is_some() && self.parameter(a).is_some(),
        }
    }
    fn touch_value(&self, aim: &Option<(Owner, Param)>) -> Option<f32> {
        match aim {
            Some((owner, param)) => self.param_now(*owner, param),
            None => Some(self.now.session.master / 1.5),
        }
    }
    /// Everything that happens to a contact on a control of its own.
    pub(super) fn touch_grip(&mut self, c: Contact) -> Result<()> {
        match c.phase {
            Phase::Down => {
                let Some(s) = self.touch_spot(c.id) else {
                    return Ok(());
                };
                self.grip_begin(s, c)
            }
            Phase::Move => self.grip_move(c),
            Phase::Up | Phase::Cancel => {
                let moved = match c.phase {
                    Phase::Up => self.grip_move(c),
                    _ => Ok(()),
                };
                moved.and(self.grip_end(c))
            }
            _ => Ok(()),
        }
    }
    fn grip_begin(&mut self, s: Spot, c: Contact) -> Result<()> {
        let all = &self.touch.grips.all;
        let on = |g: &Grip| matches!(g.held, Held::Turn { action, .. } if action == s.hit.action);
        let held = match s.hit.action {
            _ if self.ink_barrel(&c) == Some(settings::Barrel::Ring) => {
                match self.ring_open(&s.hit, s.at, Some(c.id))? {
                    true => Held::Ring,
                    false => return Ok(()),
                }
            }
            a if all.iter().any(on) => Held::Fine(a),
            Action::Hand(part @ tools::Part::Pick(..)) => {
                self.tool_borrow(tools::lent::By::Finger(c.id), |a| a.tool_action(part))?;
                Held::Hand
            }
            Action::Touch(Part::Mod(m)) => {
                self.mod_down(m);
                Held::Mod(m)
            }
            a @ (Action::Piano(piano::Part::Keys) | Action::Touch(Part::Board)) => {
                match self.board_down(a, &c) {
                    Some(play) => Held::Key(play),
                    None => return Ok(()),
                }
            }
            Grid(part @ (Slot::Cell(i, j) | Slot::Play(i, j))) => match self.slot_gates(i, j) {
                true => {
                    self.slot_press(i, j, true)?;
                    Held::Gate(i, j)
                }
                false => Held::Slot(part),
            },
            Grid(part @ Slot::Rail(id, j)) => {
                let i = session::launcher::sweeps::Rail::Bus(id).number();
                match self.slot_gates(i, j) {
                    true => {
                        self.slot_press(i, j, true)?;
                        Held::Gate(i, j)
                    }
                    false => Held::Slot(part),
                }
            }
            Device(device::Part::Handle(i)) => {
                let base = self.now.clone();
                let point = self.point_take(i, s.at)?;
                self.touch.grips.base.get_or_insert(base);
                Held::Point(point)
            }
            Action::Patch(patch::Part::Canvas) => {
                let id = self.pad_at(s.at).context("This pad is gone")?;
                self.pad_move(id, s.at)?;
                Held::Pad(id)
            }
            Grid(part @ (Slot::Scene(_) | Slot::Group(..))) => Held::Slot(part),
            a => match self.grip_way(&s.hit) {
                Some(way) => {
                    let takes = self.recording() || self.midi_recording();
                    ensure!(!takes || self.writes_beside_takes(a), "Stop recording first");
                    let aim = self.parameter(a);
                    let Some(value) = self.touch_value(&aim) else {
                        return Ok(());
                    };
                    if self.touch.grips.is_empty() {
                        self.grip_choose(a, s.at)?;
                    }
                    Held::Turn {
                        action: a,
                        aim,
                        value,
                        way,
                    }
                }
                None if self.touch.lone.is_some() => return Ok(()),
                None => {
                    self.touch.lone = Some(Lone {
                        id: c.id,
                        off: s.off,
                        from: s.at,
                        at: s.at,
                        frames: false,
                        before: self.touch_before(),
                    });
                    self.wave_clicks(1);
                    self.finger_press(s.at.0, s.at.1)?;
                    Held::Pointer
                }
            },
        };
        self.touch.did |= !matches!(held, Held::Mod(_) | Held::Hand);
        self.touch.grips.all.push(Grip {
            id: c.id,
            hit: s.hit,
            held,
            first: c,
            last: c,
            moved: false,
            off: s.off,
        });
        Ok(())
    }
    /// The first finger on a strip chooses it, as a click does.
    fn grip_choose(&mut self, a: Action, at: (f32, f32)) -> Result<()> {
        use mixer::Part as M;
        match a {
            Volume(_) | Pan(_) => match self.strip_under(at.0, at.1) {
                Some(n) => self.mixer_touch(n, a),
                None => Ok(()),
            },
            Strip(M::Volume(n) | M::Pan(n) | M::Send(n, _)) => self.mixer_select(n.into()),
            _ => Ok(()),
        }
    }
    fn grip_move(&mut self, c: Contact) -> Result<()> {
        let Some(n) = self.touch.grips.all.iter().position(|g| g.id == c.id) else {
            return Ok(());
        };
        let mut g = self.touch.grips.all[n].clone();
        let far = (c.x - g.first.x).hypot(c.y - g.first.y);
        let slop = match g.held {
            Held::Turn { .. } | Held::Point(_) | Held::Pad(_) => SETTLES,
            _ => crate::touch::gestures::SLOP,
        };
        let begins = !g.moved && far >= self.touch.mm(slop);
        g.moved |= begins;
        if begins && self.touch.asks.take().is_some() {
            self.hover = None;
        }
        let mut was = std::mem::replace(&mut g.last, c);
        if begins {
            // What it takes to settle is no movement of the control.
            let share = self.touch.mm(slop) / far.max(0.01);
            was.x = g.first.x + (c.x - g.first.x) * share;
            was.y = g.first.y + (c.y - g.first.y) * share;
        }
        let done = match &mut g.held {
            Held::Turn { .. } | Held::Point(_) | Held::Pad(_) if !g.moved => Ok(()),
            Held::Point(p) => self.finger_point_move(p, (c.x + g.off.0, c.y + g.off.1)),
            Held::Pad(id) => self.pad_move(*id, (c.x + g.off.0, c.y + g.off.1)),
            Held::Turn {
                action,
                aim,
                value,
                way,
            } => {
                let there = |c: Contact| Contact {
                    x: c.x + g.off.0,
                    y: c.y + g.off.1,
                    ..c
                };
                let by = self.grip_turn(*action, *way, &g.hit, &there(was), &there(c));
                let next = (*value + by).clamp(0., 1.);
                let same = next == *value;
                *value = next;
                let (aim, v) = (aim.clone(), *value);
                match same {
                    true => Ok(()),
                    false => self.grip_set(&aim, v, c.at),
                }
            }
            Held::Slot(part) if begins => {
                let part = *part;
                return self.grip_carry(n, g, part);
            }
            Held::Scroll => {
                self.grip_scroll(&was, &c);
                Ok(())
            }
            Held::Pointer => {
                self.touch_follow(&c);
                Ok(())
            }
            Held::Key(play) => {
                self.board_move(g.hit.action, play, &c);
                Ok(())
            }
            Held::Ring => {
                self.ring_follow(&c);
                Ok(())
            }
            Held::Slot(_) | Held::Fine(_) | Held::Gate(..) | Held::Mod(_) | Held::Hand => Ok(()),
        };
        self.touch.grips.all[n] = g;
        done
    }
    /// The finger that has held something for longest.
    pub(super) fn grip_first(&self) -> Option<Id> {
        self.touch.grips.all.first().map(|g| g.id)
    }
    /// A finger that rests on one control wants to know what it is.
    pub(super) fn grip_rests(&mut self) {
        self.slot_rests();
        let [g] = &self.touch.grips.all[..] else { return };
        let still = matches!(g.held, Held::Turn { .. }) && !g.moved;
        let long = self.touch.now.saturating_sub(g.first.at) >= crate::touch::gestures::LONG;
        if !still || !long || self.touch.asks.is_some() {
            return;
        }
        if let Some(s) = self.touch_spot(g.id) {
            self.touch_ask(&s);
        }
    }
    /// On a slot or a scene it opens the ring for it, and launches nothing.
    fn slot_rests(&mut self) {
        let now = self.touch.now;
        let old = |g: &Grip| now.saturating_sub(g.first.at) >= crate::touch::gestures::LONG;
        let still = |g: &Grip| matches!(g.held, Held::Slot(_)) && !g.moved && old(g);
        let Some(n) = self.touch.grips.all.iter().position(still) else {
            return;
        };
        if self.touch.grips.all.len() > 1 || self.touch.lone.is_some() {
            return;
        }
        let g = &self.touch.grips.all[n];
        let (hit, id) = (g.hit, g.id);
        let at = (g.first.x + g.off.0, g.first.y + g.off.1);
        if self.ring_open(&hit, at, Some(id)).unwrap_or(false) {
            self.touch.grips.all[n].held = Held::Ring;
        }
    }
    /// How much of the whole way a movement is.
    fn grip_turn(&self, a: Action, way: Way, hit: &Hit, from: &Contact, to: &Contact) -> f32 {
        let fine = |g: &Grip| g.held == Held::Fine(a);
        let mut by = match self.touch.grips.all.iter().any(fine) || self.midi.roll.mods.shift {
            true => FINE,
            false => 1.,
        };
        // How far the finger is beside the way that counts.
        let past = |at: f32, from: f32, len: f32| (from - at).max(at - from - len).max(0.);
        let beside = match way {
            Way::Up(_) => past(to.x, hit.x, hit.w),
            Way::Across(_) => past(to.y, hit.y, hit.h),
            // Farther away the same movement is less of a turn already.
            Way::Round(..) => 0.,
        };
        let free = self.touch.mm(BESIDE);
        if beside > free {
            by *= free / beside;
        }
        by * match way {
            Way::Up(all) => (from.y - to.y) / all,
            Way::Across(all) => (to.x - from.x) / all,
            Way::Round(x, y) => {
                let least = self.touch.mm(MIDDLE);
                let angle = |c: &Contact| {
                    let (dx, dy) = (c.x - x, c.y - y);
                    (dx.hypot(dy) >= least).then(|| dy.atan2(dx).to_degrees())
                };
                match (angle(from), angle(to)) {
                    (Some(a), Some(b)) => ((b - a + 540.).rem_euclid(360.) - 180.) / ROUND,
                    _ => 0.,
                }
            }
        }
    }
    /// Give a parameter the value that a finger has moved it to, `at` which
    /// time.
    pub(super) fn grip_set(
        &mut self,
        aim: &Option<(Owner, Param)>,
        v: f32,
        at: Duration,
    ) -> Result<()> {
        let Some((owner, param)) = aim.clone() else {
            self.midi_master(v * 1.5)?;
            self.touch.grips.step = Some(self.now.id);
            return Ok(());
        };
        if self.strand_writes(owner) && param != Param::Tempo {
            let ago = self.touch.now.saturating_sub(at);
            self.finger(owner, param, v, ago);
            return Ok(());
        }
        self.param_moved(owner, param, v)?;
        self.touch.grips.step = Some(self.now.id);
        if self.play.is_some() && !self.live.running {
            let now = Instant::now();
            let due = self.touch.grips.heard.filter(|t| *t > now);
            let due = due.unwrap_or(now + FOLLOW);
            self.touch.grips.heard = Some(due);
            self.param_rest(Some(due));
        }
        Ok(())
    }
    fn grip_end(&mut self, c: Contact) -> Result<()> {
        let Some(n) = self.touch.grips.all.iter().position(|g| g.id == c.id) else {
            return Ok(());
        };
        let g = self.touch.grips.all.remove(n);
        let lifted = c.phase == Phase::Up;
        let done = match g.held {
            Held::Turn { action, aim, .. } => {
                if let Some((owner, param)) = &aim {
                    self.let_go_of(*owner, param);
                }
                let spot = Spot {
                    id: g.id,
                    at: (g.first.x + g.off.0, g.first.y + g.off.1),
                    off: g.off,
                    hit: g.hit,
                    what: What::Grip,
                    surface: 0,
                };
                match lifted && !g.moved && !self.glass_opens(&spot, &g.first) {
                    true => self.grip_tap(action, &aim, &g.first, c.at),
                    false => Ok(()),
                }
            }
            Held::Gate(i, j) => self.slot_press(i, j, false),
            Held::Mod(m) => {
                self.mod_up(m, lifted);
                Ok(())
            }
            Held::Hand => {
                let down = c.at.saturating_sub(g.first.at);
                self.tool_let_go(tools::lent::By::Finger(c.id), Some(down));
                Ok(())
            }
            Held::Ring => match lifted {
                true => self.ring_lift(&c).unwrap_or(Ok(())),
                false => {
                    self.ring_undo(c.id);
                    Ok(())
                }
            },
            Held::Key(_) => {
                self.board_up(&c);
                Ok(())
            }
            Held::Point(_) => {
                let more = |g: &Grip| matches!(g.held, Held::Point(_));
                match self.touch.grips.all.iter().any(more) {
                    true => Ok(()),
                    false => match self.touch.grips.base.take() {
                        Some(base) => self.points_done(base),
                        None => Ok(()),
                    },
                }
            }
            Held::Pad(_) => {
                let more = |g: &Grip| matches!(g.held, Held::Pad(_));
                match self.touch.grips.all.iter().any(more) {
                    true => Ok(()),
                    false => self.pads_done(),
                }
            }
            Held::Slot(part) if lifted && !g.moved => {
                self.focus_panel();
                self.grid_do(part)
            }
            Held::Pointer => match lifted {
                true => self.touch_end(&c),
                false => self.touch_undo(c.id),
            },
            Held::Slot(_) | Held::Fine(_) | Held::Scroll => Ok(()),
        };
        if self.touch.grips.is_empty() {
            // The next finger begins a step of its own.
            self.touch.grips.step = None;
            self.touch.grips.heard = None;
            self.param_rest(None);
        }
        done
    }
    /// A tap on a control: two put it back to rest. Those of a page step on
    /// with one, as they do with a click.
    fn grip_tap(
        &mut self,
        a: Action,
        aim: &Option<(Owner, Param)>,
        first: &Contact,
        now: Duration,
    ) -> Result<()> {
        if now.saturating_sub(first.at) >= crate::touch::gestures::LONG {
            return Ok(());
        }
        if let Tool(_) = a {
            let hit = Hit { action: a, x: 0., y: 0., w: 0., h: 0. };
            let hit = self.hits.iter().rev().find(|h| h.action == a).copied().unwrap_or(hit);
            let hand = choices::Hand::Pointer(hit, hit.x, hit.y);
            return self.by_hand(hand, |s| s.action(a));
        }
        let last = self.touch.grips.tapped.take();
        let twice = |(at, b)| a == b && first.at.saturating_sub(at) <= crate::touch::gestures::TWICE;
        if !last.is_some_and(twice) {
            self.touch.grips.tapped = Some((now, a));
            return Ok(());
        }
        match self.grip_rest(aim) {
            Some(v) => {
                let done = self.grip_set(aim, v, now);
                if let Some((owner, param)) = aim {
                    self.let_go_of(*owner, param);
                }
                done
            }
            None => Ok(()),
        }
    }
    /// The value of a control at rest, where there is one.
    fn grip_rest(&self, aim: &Option<(Owner, Param)>) -> Option<f32> {
        let Some((owner, param)) = aim else {
            return Some(1. / 1.5);
        };
        let s = &self.now.session;
        let scale = auto::info(s, *owner, param)?.scale;
        Some(match param {
            Param::Volume | Param::Send(_) => scale.norm(1.),
            Param::Balance => scale.norm(0.),
            Param::Insert { fx, knob, .. } => {
                let d = Device::new(*fx);
                scale.norm(match knob {
                    auto::Knob::Amount => d.amount,
                    auto::Knob::Feedback => d.feedback,
                    auto::Knob::Mix => d.mix,
                })
            }
            Param::Module { kind, param, .. } => {
                let spec = kind.specs().get(usize::from(*param))?;
                spec.norm(spec.default)
            }
            _ if *owner == Owner::PROJECT => {
                let plain = audio::routing::Master::default();
                match param {
                    Param::CueLevel => plain.cue / 2.,
                    p => plain.value(p)?,
                }
            }
            _ => return None,
        })
    }

    // ------------------------------------------------------------- launcher

    /// Whether a slot plays for as long as it is held.
    fn slot_gates(&self, i: usize, j: usize) -> bool {
        let cue = self.cue_at(i, j);
        cue.is_some_and(|c| c.mode == session::launcher::Mode::Gate)
    }
    /// A finger leaves its slot. Beside other fingers it scrolls, and they do.
    fn grip_carry(&mut self, n: usize, mut g: Grip, part: Slot) -> Result<()> {
        let slot = |g: &Grip| matches!(g.held, Held::Slot(_) | Held::Scroll);
        let several = self.touch.grips.all.iter().filter(|g| slot(g)).count() > 1;
        if several {
            for g in self.touch.grips.all.iter_mut().filter(|g| slot(g)) {
                g.held = Held::Scroll;
            }
            self.touch.view.grid = (0., 0.);
            return Ok(());
        }
        if self.touch.lone.is_some() {
            return Ok(());
        }
        let (x, y) = (g.first.x + g.off.0, g.first.y + g.off.1);
        self.touch.lone = Some(Lone {
            id: g.id,
            off: g.off,
            from: (x, y),
            at: (x, y),
            frames: false,
            before: self.touch_before(),
        });
        let last = g.last;
        g.held = Held::Pointer;
        self.touch.grips.all[n] = g;
        self.focus_panel();
        self.grid_press(part, x, y)?;
        self.touch_follow(&last);
        Ok(())
    }
    /// Fingers that scroll the launcher together count by their share.
    fn grip_scroll(&mut self, from: &Contact, to: &Contact) {
        let scrolls = |g: &&Grip| g.held == Held::Scroll;
        let n = self.touch.grips.all.iter().filter(scrolls).count().max(1) as f32;
        self.touch_scroll_grid((to.x - from.x) / n, (to.y - from.y) / n);
    }
}
