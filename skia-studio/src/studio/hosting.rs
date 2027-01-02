// SPDX-License-Identifier: GPL-3.0-or-later
//! The page about how a plug-in runs: what it shares its process with, and how
//! it is brought back.
use super::*;
use crate::{
    audio::plugins::{
        live::{self, Status},
        Apart, Plugin, Rules,
    },
    bridge::Tool,
};

const ALONE: &str = "This plug-in is not here in another format";
const WAIT: &str = "Stop playback first: plug-ins start again for this";

/// The names of some plug-ins, or how many there are of them.
fn few(names: &[String]) -> String {
    match names {
        [] => say("Nothing").into(),
        [a] => a.clone(),
        [a, b] => told!("{a}, {b}", a, b),
        all => told!("{all} others", all = all.len()),
    }
}
/// The one before or after, with ends that meet.
pub(super) fn turned<T: Copy + PartialEq>(all: &[T], now: T, d: i32) -> T {
    let at = all.iter().position(|x| *x == now).unwrap_or(0) as i32;
    all[(at + d).rem_euclid(all.len() as i32) as usize]
}

impl Studio {
    /// How plug-ins are kept apart here. Read once, as only this changes it.
    pub(super) fn plugin_rules(&self) -> &Rules {
        self.hosted.rules.get_or_init(Rules::load)
    }
    /// Plug-ins of the project that have stopped.
    pub(super) fn plugins_stopped(&self) -> Vec<u64> {
        let all = self.now.session.seats().into_iter().map(|x| x.2.uid());
        all.filter(|uid| live::find(*uid).is_some_and(|i| matches!(i.status(), Status::Failed(_))))
            .collect()
    }
    pub(super) fn hosting_tools(&self, p: &Plugin, out: &mut Vec<Tool>) {
        let rules = self.plugin_rules();
        let own = rules.own(p);
        let others = live::find(p.uid()).map_or(vec![], |i| i.others());
        let others: Vec<String> = others.into_iter().map(|o| o.1).collect();
        let stopped = self.plugins_stopped().len();
        out.extend([
            tool(
                "Process",
                "This plug-in",
                own.map_or(say("As all others").into(), |a| say(a.name()).to_string()),
                own.is_some(),
            ),
            tool("Process", "All others", rules.all.name(), false),
            tool("Process", "Shared with", few(&others), !others.is_empty()),
            tool(
                "Process",
                "Bring back",
                match stopped {
                    0 => say("None stopped").into(),
                    n => told!("{n} stopped", n),
                },
                stopped > 0,
            ),
            tool(
                "Playing",
                "Bypass",
                match (self.plugin_bypassed(p), p.own_bypass()) {
                    (true, Some(_)) => "On, by itself",
                    (true, None) => "On",
                    (false, _) => "Off",
                },
                self.plugin_bypassed(p),
            ),
        ]);
        self.window_tools(p, out);
        let missing = !p.path().exists();
        let other = self.census().twin(p);
        out.push(tool(
            "Format",
            "Other format",
            match (&other, missing) {
                (Some(t), true) => told!("Use {format}, as this one is missing", format = t.format),
                (Some(t), false) => told!("{format} is here, too", format = t.format),
                (None, _) => say("Not here").into(),
            },
            missing && other.is_some(),
        ));
    }
    /// Check the same plug-in in its other format, to put it in the place of
    /// this one. A project never does that by itself.
    fn plugin_exchange(&mut self, p: &Plugin) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let twin = self.census().twin(p).context(ALONE)?;
        self.mix_check(twin.path, twin.id)?;
        self.hosted.exchanging = Some(p.uid());
        self.status = said!("Checking {what} as {format}…", what = p.name(), format = twin.format);
        Ok(())
    }
    pub(super) fn plugin_exchange_now(&mut self) -> Result<()> {
        let p = self.hosted_seat().context(hosted::NONE)?.2.clone();
        self.plugin_exchange(&p)
    }
    pub(super) fn twin_refusal(&self) -> Option<&'static str> {
        let Some((_, _, p)) = self.hosted_seat() else {
            return Some(hosted::NONE);
        };
        self.census().twin(p).is_none().then_some(ALONE)
    }
    /// The other format has been checked. False if nobody asked for that.
    pub(super) fn plugin_exchanged(&mut self, list: &[Plugin]) -> Result<bool> {
        let Some(uid) = self.hosted.exchanging.take() else {
            return Ok(false);
        };
        let seat = self.now.session.seat_of(uid);
        let seat = seat.context("Approved. This plug-in is gone")?;
        let new = list.first().context("Nothing in this file fits")?.clone();
        let format = match new.path().extension().is_some_and(|x| x == "clap") {
            true => "CLAP",
            false => "VST3",
        };
        let name = new.name();
        self.saying = Some(told!("{name} as {format}", name, format));
        let (mut lost, mut now) = (vec![], None);
        let done = self.change(|s, _, _| {
            lost = s.exchange_plugin(seat, new)?;
            now = s.plugin(seat).map(|p| p.uid());
            audio::routing::check(s)
        });
        self.saying = None;
        done?;
        self.hosted.uid = now.context(hosted::NONE)?;
        self.status = match lost.is_empty() {
            true => said!("{name} is the {format} one now   •   Settings by name", name, format),
            false => said!("{name} is the {format} one now   •   Left out: {lost}", name, format, lost = lost.join(", ")),
        };
        Ok(true)
    }
    /// Whether a plug-in lets through what it gets: by its own switch, or
    /// because it is switched off here.
    fn plugin_bypassed(&self, p: &Plugin) -> bool {
        let s = &self.now.session;
        let seat = s.seat_of(p.uid());
        let off = s.seats().iter().any(|x| Some(x.0) == seat && !x.1);
        let own = p.own_bypass().zip(seat).and_then(|(x, seat)| {
            let param = hosted::address(seat, p, x.id);
            self.param_now(seat.owner, &param)
        });
        off || own.is_some_and(|x| x >= 0.5)
    }
    /// Bypass a plug-in, or let it work again. One with a switch of its own does
    /// that itself: it goes on running and is as late as ever, so that nothing
    /// moves. Any other is switched off, and the mix no longer waits for it.
    pub(super) fn plugin_bypass(&mut self, uid: u64) -> Result<()> {
        let s = &self.now.session;
        let seat = s.seat_of(uid).context("This plug-in is gone")?;
        let p = s.plugin(seat).context("This plug-in is gone")?.clone();
        let on = s.seats().iter().any(|x| x.0 == seat && x.1);
        let now = self.plugin_bypassed(&p);
        match p.own_bypass() {
            Some(x) if on => {
                let param = hosted::address(seat, &p, x.id);
                self.param_moved(seat.owner, param, f32::from(!now))?;
            }
            _ => self.plugin_power(seat, !on)?,
        }
        self.status = match (now, p.own_bypass().is_some() && on) {
            (true, _) => said!("{what} works again", what = p.name()),
            (false, true) => said!("{what} bypasses itself and keeps its latency", what = p.name()),
            (false, false) => said!("{what} is switched off", what = p.name()),
        };
        Ok(())
    }
    pub(super) fn plugin_bypass_now(&mut self) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let shown = self.hosted_seat().context(hosted::NONE)?.2.uid();
        self.plugin_bypass(shown)
    }
    pub(super) fn hosting_tool(&mut self, p: &Plugin, k: usize, d: i32) -> Result<()> {
        match k {
            2 => {
                let mut all = vec![None];
                all.extend(Apart::ALL.map(Some));
                let to = turned(&all, self.plugin_rules().own(p), d);
                self.plugin_apart(Some(p), to)
            }
            3 => {
                let to = turned(&Apart::ALL, self.plugin_rules().all, d);
                self.plugin_apart(None, Some(to))
            }
            4 => {
                let others = live::find(p.uid()).map_or(vec![], |i| i.others());
                let names: Vec<_> = others.into_iter().map(|o| o.1).collect();
                self.status = match names.is_empty() {
                    true => said!("{what} shares its process with nothing else", what = p.name()),
                    false => said!("In the same process: {names}", names = names.join(", ")),
                };
                Ok(())
            }
            5 => self.plugins_bring_back(),
            6 => self.plugin_bypass(p.uid()),
            7..=10 => self.window_tool(p, k - 7, d),
            11 => self.plugin_exchange(p),
            _ => bail!("Unknown control"),
        }
    }
    /// Choose what plug-ins share their processes with: one of them, or all that
    /// have no choice of their own. Those that run start again where they
    /// belong, with the settings that they had.
    pub(super) fn plugin_apart(&mut self, p: Option<&Plugin>, to: Option<Apart>) -> Result<()> {
        ensure!(self.play.is_none(), WAIT);
        let before = self.plugin_rules().clone();
        let now = match p {
            Some(p) => Rules::set_own(p, to),
            None => Rules::set_all(to.unwrap_or_default()),
        }
        .context("The choice could not be kept")?;
        let seats = self.now.session.seats();
        let other = seats.iter().filter(|x| before.of(x.2) != now.of(x.2));
        let other: Vec<u64> = other.map(|x| x.2.uid()).collect();
        let other: Vec<u64> = other
            .into_iter()
            .filter(|uid| live::find(*uid).is_some())
            .collect();
        self.hosted_flush();
        self.hosted.rules = now.into();
        self.plugins_again(&other)?;
        let rules = self.plugin_rules();
        let means = p.map_or(rules.all, |p| rules.of(p));
        self.status = said!("{means}   •   {risk}", means = means.name(), risk = means.risk());
        Ok(())
    }
    /// Start every plug-in again that has stopped.
    pub(super) fn plugins_bring_back(&mut self) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let all = self.plugins_stopped();
        ensure!(!all.is_empty(), "No plug-in has stopped");
        self.plugins_restore(&all)?;
        self.plugins_again(&all)?;
        self.status = said!("{what} loading again", what = arrange::count(all.len(), "plug-in"));
        Ok(())
    }
    pub(super) fn stopped_refusal(&self) -> Option<&'static str> {
        self.plugins_stopped()
            .is_empty()
            .then_some("No plug-in has stopped")
    }
}
