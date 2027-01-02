// SPDX-License-Identifier: GPL-3.0-or-later
//! Knobs of nobody's: a bank of values outside of any device that scripts turn
//! and show. The user gives them something to do by learning, as if they were
//! the controls of one more port. A knob that moves a setting stands where that
//! setting is. Values and names are not kept: scripts set them when they start.
use super::*;
use session::control::Signal;

pub const COUNT: usize = 64;
/// The name of their port in a mapping. Knob 5 is controller 5 there.
pub const PORT: &str = "User knobs";
const LONGEST: usize = 60;

#[derive(Clone, Debug, Default)]
struct Knob {
    value: f32,
    name: String,
    text: String,
}
pub struct Bank(Vec<Knob>);
impl Default for Bank {
    fn default() -> Self {
        Self(vec![Knob::default(); COUNT])
    }
}

fn short(text: &str) -> String {
    let plain = text.chars().filter(|c| !c.is_control());
    plain.take(LONGEST).collect()
}

impl Studio {
    /// The mappings of a knob: those of the project, or else those that work
    /// everywhere.
    fn user_spots(&self, n: usize) -> Vec<Spot> {
        let signal = Signal::Cc(n as u8 + 1);
        let scopes = [
            (Scope::Project, &self.now.session.mappings[..]),
            (Scope::Global, &self.control.global[..]),
        ];
        for (scope, all) in scopes {
            let mine = |x: &Mapping| x.from.port == PORT && x.from.signal == signal;
            let found: Vec<Spot> = (0..all.len())
                .filter(|&i| mine(&all[i]))
                .map(|at| Spot {
                    scope,
                    profile: String::new(),
                    at,
                })
                .collect();
            if !found.is_empty() {
                return found;
            }
        }
        vec![]
    }
    /// The first setting that a knob moves, and its mapping.
    fn user_goal(&self, n: usize) -> Option<(Mapping, Aim, f32, u32)> {
        self.user_spots(n).iter().find_map(|spot| {
            let m = self.mapping(spot)?;
            let (aim, now, steps) = self.control_goal(&m.to)?;
            Some((m.clone(), aim, now, steps))
        })
    }
    pub(super) fn user_value(&self, n: usize) -> f32 {
        match self.user_goal(n) {
            Some((m, _, now, _)) if m.low != m.high => {
                let x = ((now - m.low) / (m.high - m.low)).clamp(0., 1.);
                if m.invert {
                    1. - x
                } else {
                    x
                }
            }
            _ => self.control.user.0[n].value,
        }
    }
    pub(super) fn user_name(&self, n: usize) -> String {
        let own = &self.control.user.0[n].name;
        if !own.is_empty() {
            return own.clone();
        }
        let spot = self.user_spots(n).into_iter().next();
        let mapped = spot.and_then(|s| self.mapping(&s).cloned());
        mapped.map_or_else(|| told!("Knob {number}", number = n + 1), |m| self.goal_name(&m))
    }
    pub(super) fn user_text(&self, n: usize) -> String {
        if let Some((_, Aim::Param(owner, param), now, _)) = self.user_goal(n) {
            if let Some(info) = auto::info(&self.now.session, owner, &param) {
                return info.scale.show(now);
            }
        }
        let k = &self.control.user.0[n];
        match k.text.is_empty() {
            true => told!("{what:.0}%", what = self.user_value(n) * 100.),
            false => k.text.clone(),
        }
    }
    pub(super) fn user_steps(&self, n: usize) -> u32 {
        self.user_goal(n).map_or(0, |g| g.3)
    }
    pub(super) fn user_call(&mut self, n: usize, name: &str) {
        self.control.user.0[n].name = short(name);
    }
    pub(super) fn user_write(&mut self, n: usize, text: &str) {
        self.control.user.0[n].text = short(text);
    }
    /// A knob was turned. Whoever is `far` can neither be learned nor reach a
    /// command that is not for the network.
    pub(super) fn user_turn(&mut self, n: usize, v: f32, ago: Duration, far: bool) {
        if self.control.learn.is_some() && !far {
            self.control.user.0[n].value = v;
            return self.user_learn(n);
        }
        let spots = self.user_spots(n);
        self.control.user.0[n].value = v;
        let m = Move {
            signal: Signal::Cc(n as u8 + 1),
            channel: 0,
            value: Value::At(v, None),
        };
        for spot in spots {
            let refused = self.mapping(&spot).is_none_or(|x| match &x.to {
                Goal::Command(id) => far && !net::host::allowed(id),
                goal => far && self.connects(goal),
            });
            if !refused {
                self.control_mapped(spot, &m, ago);
            }
        }
    }
    /// It would choose what a device is connected to.
    fn connects(&self, goal: &Goal) -> bool {
        let goal = self.control_goal(goal);
        matches!(goal, Some((Aim::Param(_, p), ..)) if net::connector(&p))
    }
    /// The commands that a knob gives.
    pub(super) fn user_commands(&self, n: usize) -> Vec<String> {
        let all = self.user_spots(n).into_iter();
        all.filter_map(|spot| match &self.mapping(&spot)?.to {
            Goal::Command(id) => Some(id.clone()),
            _ => None,
        })
        .collect()
    }
    /// It is what the learning waited for.
    fn user_learn(&mut self, n: usize) {
        let Some(learn) = self.control.learn.take() else {
            return;
        };
        self.midi.learning_done();
        let from = Source {
            port: PORT.into(),
            channel: None,
            signal: Signal::Cc(n as u8 + 1),
        };
        let mut m = Mapping::new(from, learn.goal);
        // The knob is told where the setting is, so it has nothing to wait for.
        m.takeover = Takeover::Jump;
        m.high = learn.high;
        if m.to == Goal::Bus(0, Param::Tempo) {
            (m.low, m.high) = pace::LEARNED.map(auto::song::norm).into();
        }
        m.label = learn.label.chars().take(200).collect();
        let said = told!("User knob {number} now moves {label}", number = n + 1, label = m.label);
        self.status = match self.mapping_add(m) {
            Ok(_) => said.into(),
            Err(e) => said!("{e:#}", e),
        };
    }
}
