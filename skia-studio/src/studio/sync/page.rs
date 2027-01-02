// SPDX-License-Identifier: GPL-3.0-or-later
//! The Sync page: what this copy keeps in step with, how, and how well that
//! goes. Everything on it is an ordinary control, so the palette finds it, and
//! keys can be given to it.
use super::{meet::Leading, net::Reach, *};
use crate::bridge::Tool;

#[path = "page_midi.rs"]
pub(in crate::studio) mod midi;

const PAGE: &str = "Shared session";
const THERE: &str = "In the session";
const CLOCK: &str = "Clocks";

/// What the transport shows of all this.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub name: &'static str,
    /// It is held, and not only looked for.
    pub locked: bool,
    /// In a few words, for whoever listens to the screen or points at it.
    pub words: String,
}

fn on(on: bool) -> &'static str {
    if on {
        "On"
    } else {
        "Off"
    }
}
fn ms(micros: f64) -> String {
    // Without a sign on nothing at all.
    told!("{what:.2} ms", what = round(micros / 1e3))
}
/// Two places, and never a negative nothing.
fn round(ms: f64) -> f64 {
    (ms * 100.).round() / 100. + 0.
}
/// How far one is from another, with a sign.
pub(super) fn apart(seconds: f64) -> String {
    match round(seconds * 1e3) {
        0. => say("0.00 ms").into(),
        ms => told!("{ms:+.2} ms", ms),
    }
}
fn step<T: Copy + PartialEq>(all: &[T], now: T, d: i32) -> T {
    let at = all.iter().position(|x| *x == now).unwrap_or(0) as i32;
    all[(at + d.signum()).rem_euclid(all.len() as i32) as usize]
}

impl Studio {
    pub(in crate::studio) fn open_sync(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(0)))?;
        (self.sync.open, self.sync.midi) = (true, false);
        self.status = say("Sync   •   F1 returns to Session").into();
        Ok(())
    }
    /// The part of it that is about MIDI ports.
    pub(in crate::studio) fn open_sync_midi(&mut self) -> Result<()> {
        self.open_sync()?;
        self.sync.midi = true;
        self.status = say("MIDI clock and time code   •   F1 returns to Session").into();
        Ok(())
    }
    pub fn sync_mark(&self) -> Option<Mark> {
        if let Some(f) = self.followed() {
            let what = self.follow_text();
            return Some(match f.code {
                true => Mark {
                    name: "Code",
                    locked: f.locked,
                    words: told!("Time code: {what}. {state}", what, state = f.state),
                },
                false => Mark {
                    name: "Clock",
                    locked: f.locked,
                    words: told!("MIDI clock: {what}. {state}", what, state = f.state),
                },
            });
        }
        let meet = &self.sync.meet;
        meet.on().then(|| {
            let v = &meet.view;
            let near = meet.off.is_none_or(|s| s.abs() < 0.003);
            let locked = v.joined() && near && !meet.apart && self.meet_trouble().is_none();
            Mark {
                name: "Session",
                locked,
                words: match v.members {
                    _ if !v.joined() => say("Shared session: looking for others").into(),
                    1 => say("Shared session: nobody else is here").into(),
                    n => told!("Shared session of {n} at {bpm} BPM", n, bpm = v.timeline.bpm),
                },
            }
        })
    }
    /// Why the network does not carry the session.
    pub(super) fn meet_trouble(&self) -> Option<String> {
        self.sync.meet.link.as_ref()?.trouble()
    }

    pub(in crate::studio) fn session_toggle(&mut self) -> Result<()> {
        if self.sync.meet.on() {
            self.meet_close();
            self.sync.prefs.session = false;
            self.status = say("Left the shared session   •   The tempo stays as it is").into();
        } else {
            self.meet_open()?;
            self.sync.prefs.session = true;
            self.status = say("Looking for a shared session").into();
        }
        self.sync_store();
        Ok(())
    }
    pub(in crate::studio) fn together_toggle(&mut self) {
        self.sync.prefs.together ^= true;
        self.status = match self.sync.prefs.together {
            true => "Starts and stops with those in the session who have chosen the same",
            false => "Starts and stops by itself. A start still waits for the bar line",
        }
        .into();
        self.sync_store();
    }
    pub(in crate::studio) fn leading_step(&mut self, d: i32) {
        let now = step(&Leading::ALL, self.sync.prefs.leading, d);
        self.leading_set(now);
    }
    pub(in crate::studio) fn leading_here(&mut self) {
        self.leading_set(Leading::Here);
    }
    fn leading_set(&mut self, new: Leading) {
        self.sync.prefs.leading = new;
        self.meet_claim();
        self.status = match new {
            Leading::Automatic => {
                "A song with a tempo map leads while it plays, if no other one does already"
            }
            Leading::Here => "The session follows the tempo map of this song while it plays",
            Leading::Others => "The tempo map of this song never leads the session",
        }
        .into();
        self.sync_store();
    }
    fn reach_step(&mut self) -> Result<()> {
        self.sync.prefs.reach = match self.sync.prefs.reach {
            Reach::Computer => Reach::Network,
            Reach::Network => Reach::Computer,
        };
        if self.sync.meet.on() {
            self.meet_open()?;
        }
        self.status = match self.sync.prefs.reach {
            Reach::Computer => "Only copies on this computer can be in the session",
            Reach::Network => {
                "Copies on the local network can be in the session. It goes no further"
            }
        }
        .into();
        self.sync_store();
        Ok(())
    }

    pub(in crate::studio) fn sync_tools(&self) -> Vec<Tool> {
        if self.sync.midi {
            return self.sync_midi_tools();
        }
        let (p, meet) = (&self.sync.prefs, &self.sync.meet);
        let (v, here) = (&meet.view, meet.joined());
        let none = || "–".to_string();
        let some = |yes: bool, text: String| if yes { text } else { none() };
        let mapped = !self.now.session.one_tempo();
        let many = here && v.members > 1;
        let disputed = here && mapped && v.others_mapped > 0;
        let leads = match () {
            _ if !here || v.lead.member == 0 => say("No map").to_string(),
            _ if v.leads() => say("This song").into(),
            _ => say("Another song").into(),
        };
        let network = match (&self.meet_trouble(), p.reach) {
            _ if !meet.on() => none(),
            (Some(_), _) => say("Blocked").into(),
            (None, Reach::Computer) => say("Not used").into(),
            (None, Reach::Network) if v.heard => say("Works").into(),
            (None, Reach::Network) => say("Nobody heard").into(),
        };
        vec![
            tool(PAGE, "Take part", on(meet.on()), meet.on()),
            tool(PAGE, "Reach", meet::reach_name(p.reach), false),
            tool(PAGE, "Start together", on(p.together), p.together),
            tool(
                PAGE,
                "Tempo map",
                if disputed && p.leading == Leading::Automatic {
                    "Two songs have one"
                } else {
                    p.leading.name()
                },
                p.leading != Leading::Automatic || disputed,
            ),
            tool(PAGE, "MIDI clock and code", self.sync_words(), {
                self.following() || self.sync.enabled()
            }),
            tool(PAGE, "Back to session", self.key_text("go.session"), false),
            tool(THERE, "Members", some(here, v.members.to_string()), many),
            tool(
                THERE,
                "Session tempo",
                some(here, told!("{bpm} BPM", bpm = v.timeline.bpm)),
                meet.apart,
            ),
            tool(THERE, "Led by", some(here, leads), here && v.leads()),
            tool(
                THERE,
                "Song is off by",
                match meet.off.filter(|_| many) {
                    _ if meet.apart => say("Another tempo").into(),
                    None => none(),
                    Some(s) => apart(s),
                },
                meet.apart || meet.off.is_some_and(|s| s.abs() > 0.003),
            ),
            tool(CLOCK, "Offset", some(many, ms(v.apart)), false),
            tool(CLOCK, "Jitter", some(many, ms(v.jitter)), false),
            tool(CLOCK, "Round trip", some(many, ms(v.trip as f64)), false),
            tool(
                CLOCK,
                "Ignored packets",
                some(here, v.ignored.all().to_string()),
                v.ignored.all() > 0,
            ),
            tool(CLOCK, "Network", network, self.meet_trouble().is_some()),
        ]
    }
    pub(in crate::studio) fn sync_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let what = self.panel.tools.get(k).map(|t| t.label.clone());
        if self.sync.midi {
            if self.panel.tools.get(k).is_some_and(|t| t.group == midi::DEVICES) {
                return self.sync_device(k);
            }
            return self.sync_midi_tool(&what.context("Control changed")?, d);
        }
        let v = self.sync.meet.view;
        let here = self.sync.meet.joined();
        match &*what.context("Control changed")? {
            "Take part" => return self.session_toggle(),
            "Reach" => return self.reach_step(),
            "Start together" => self.together_toggle(),
            "Tempo map" => self.leading_step(d),
            "MIDI clock and code" => return self.open_sync_midi(),
            "Back to session" => return self.action(Action::Tab(Tab::Tools(0))),
            "Session tempo" => {
                ensure!(here, "Take part in a session first");
                ensure!(
                    self.now.session.one_tempo(),
                    "This song has a tempo map. Its tempo is set there"
                );
                return self.tempo_nudge(d.signum() as f64);
            }
            _ if !here => self.status = say("Take part in a session first").into(),
            "Members" => {
                self.status = match v.members {
                    0 | 1 => say("Nobody else is in the session").into(),
                    n => said!("{n} copies are in the session, with this one", n),
                }
            }
            "Led by" => {
                self.status = match (v.lead.member, v.leads()) {
                    (0, _) => say("Everyone in the session can set the tempo").into(),
                    (_, true) => say("The session follows the tempo map of this song").into(),
                    _ => say("The session follows the tempo map of another song").into(),
                }
            }
            "Network" => {
                self.status = self.meet_trouble().unwrap_or_else(|| {
                    say(match (self.sync.prefs.reach, v.heard) {
                        (Reach::Computer, _) => "Nothing leaves this computer",
                        (_, true) => "Others are heard over the network or on this computer",
                        _ => "Nobody else is heard. If others are there, this network may not carry packets to a group",
                    })
                    .into()
                }).into()
            }
            "Ignored packets" => {
                let i = v.ignored;
                self.status = said!(
                    "{garbage} damaged or foreign, {long} too long, {version} of another version, {replayed} old, {unasked} not asked for",
                    garbage = i.garbage,
                    long = i.long,
                    version = i.version,
                    replayed = i.replayed,
                    unasked = i.unasked
                )
            }
            "Offset" => {
                self.status = say("How far the clocks of the others are from this one, in the middle").into()
            }
            "Jitter" => self.status = say("How much single measurements of the clocks vary").into(),
            "Round trip" => {
                self.status = say("The quickest way to another member and back").into()
            }
            _ => {
                self.status = say("How far this song is from the beat of the session. Playing a little faster or slower makes up for it").into()
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
