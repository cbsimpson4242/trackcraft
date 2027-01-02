// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window tells a graph while it plays. While a part of the project is
//! played live there are two of them, so some of it goes to both.
use super::{report::Report, Side, Split};
use crate::audio::{
    automation::Owner, patching::Change, performance::Command, routing::Place, Graph, Update,
};
use crate::session::launcher::Rail;

impl Graph {
    /// Everything that is about the graph alone.
    pub(in crate::audio) fn heed(&mut self, news: Update, tx: impl Into<Report>) {
        let tx = &tx.into();
        match news {
            Update::Line(owner, param, data) => {
                let mut data = Some(data);
                self.line(owner, &param, |l| {
                    if let Some(data) = data.take() {
                        l.set_for(&param, data);
                    }
                });
            }
            Update::Touch(owner, param, v) => {
                self.line(owner, &param, |l| l.touch_for(&param, v));
            }
            Update::Strip(i, v) => {
                self.set_controls(i, v);
            }
            Update::Live(command) => self.command(command, tx),
            Update::Patch(track, way, change) => self.patch(track, way, change),
            Update::Master(v) => self.master = v,
            Update::Sound(place, way, changes) => self.set_sound(place, way, &changes),
            Update::Watch(all) => self.watch(&all),
            Update::Look(all) => self.look(&all),
            Update::Cue(tracks, buses) => self.listen_to(&tracks, &buses),
            Update::Desk(rests) => self.desk.rest(rests),
            Update::Trims(rests) => self.desk.trims.rest(&rests),
            Update::Tweak(owner, param, v) => self.tweak(owner, &param, v),
            Update::Midi(track, message) => self.midi(track, message),
            // These are for whoever has the graph.
            Update::Click(_)
            | Update::Beat(_)
            | Update::Dress(_)
            | Update::Taps(_)
            | Update::Mix(_)
            | Update::Crew(_)
            | Update::Parts(_)
            | Update::Rest
            | Update::Replace(..) => {}
        }
    }
}
/// Who has to hear of something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio) enum To {
    Both,
    One(Side),
}
impl Split {
    fn side(&self, i: usize) -> To {
        To::One(match self.has(Side::Live, i) {
            true => Side::Live,
            false => Side::Rest,
        })
    }
    fn owner(&self, owner: Owner, buses: &[u16]) -> To {
        match owner.host() {
            Owner::Track(i) => self.side(i),
            Owner::Bus(id) => match buses.iter().position(|b| *b == id) {
                Some(k) => self.side(self.tracks + k),
                None => To::Both,
            },
            _ => To::Both,
        }
    }
    /// `buses` are the numbers of all buses, in their order.
    pub fn concerns(&self, news: &Update, buses: &[u16]) -> To {
        match news {
            Update::Line(owner, ..) | Update::Touch(owner, ..) | Update::Tweak(owner, ..) => {
                self.owner(*owner, buses)
            }
            Update::Patch(track, ..) | Update::Midi(track, _) => self.side(*track),
            Update::Sound(Place::Track(i), ..) => self.side(*i),
            Update::Sound(Place::Bus(k), ..) => self.side(self.tracks + k),
            Update::Live(Command::Bank(b)) => self.side(b.track()),
            Update::Live(Command::Sweep(s)) => match Rail::numbered(s.number()) {
                Some(rail) => self.owner(rail.owner(), buses),
                None => self.side(s.number()),
            },
            // The last of the mix is made in the live part.
            Update::Click(_) | Update::Beat(_) | Update::Dress(_) | Update::Mix(_) | Update::Rest => {
                To::One(Side::Live)
            }
            Update::Crew(_) => To::One(Side::Rest),
            // Solos and the like are looked at in both.
            Update::Strip(..)
            | Update::Live(_)
            | Update::Master(_)
            | Update::Watch(_)
            | Update::Look(_)
            | Update::Cue(..)
            | Update::Desk(_)
            | Update::Trims(_)
            | Update::Taps(_)
            | Update::Parts(_)
            | Update::Replace(..) => To::Both,
        }
    }
}
impl Update {
    /// The same again, unless there can only be one of it.
    pub(in crate::audio) fn twin(&self) -> Option<Self> {
        Some(match self {
            Self::Line(owner, param, data) => Self::Line(*owner, param.clone(), data.clone()),
            Self::Touch(owner, param, v) => Self::Touch(*owner, param.clone(), *v),
            Self::Tweak(owner, param, v) => Self::Tweak(*owner, param.clone(), *v),
            Self::Strip(i, v) => Self::Strip(*i, *v),
            Self::Live(c) => Self::Live(c.twin()?),
            Self::Patch(track, way, change) => {
                let change = match change {
                    Change::Whole(_) => return None,
                    Change::Setting(node, param, v) => Change::Setting(*node, *param, *v),
                    Change::Control(channel, cc, v) => Change::Control(*channel, *cc, *v),
                };
                Self::Patch(*track, *way, change)
            }
            Self::Master(v) => Self::Master(*v),
            Self::Sound(place, way, all) => Self::Sound(*place, *way, all.clone()),
            Self::Watch(all) => Self::Watch(all.clone()),
            Self::Look(all) => Self::Look(all.clone()),
            Self::Click(on) => Self::Click(*on),
            Self::Beat(beat) => Self::Beat(*beat),
            Self::Dress(style) => Self::Dress(*style),
            Self::Cue(tracks, buses) => Self::Cue(tracks.clone(), buses.clone()),
            Self::Desk(rests) => Self::Desk(*rests),
            Self::Trims(rests) => Self::Trims(rests.clone()),
            Self::Midi(track, message) => Self::Midi(*track, *message),
            Self::Rest => Self::Rest,
            Self::Taps(_)
            | Self::Mix(_)
            | Self::Crew(_)
            | Self::Parts(_)
            | Self::Replace(..) => return None,
        })
    }
}
impl Command {
    pub fn twin(&self) -> Option<Self> {
        Some(match self {
            Self::Launch(track, slot) => Self::Launch(*track, *slot),
            Self::Second(track, slot) => Self::Second(*track, *slot),
            Self::Press(track, slot) => Self::Press(*track, *slot),
            Self::Other(track, slot) => Self::Other(*track, *slot),
            Self::Release(track, slot) => Self::Release(*track, *slot),
            Self::Return(track) => Self::Return(*track),
            Self::Halt(track) => Self::Halt(*track),
            Self::Among {
                tracks,
                slot,
                stop,
                bus,
                second,
            } => Self::Among {
                tracks: *tracks,
                slot: *slot,
                stop: *stop,
                bus: *bus,
                second: *second,
            },
            Self::Plan {
                track,
                slot,
                stop,
                frame,
            } => Self::Plan {
                track: *track,
                slot: *slot,
                stop: *stop,
                frame: *frame,
            },
            Self::Cancel(track) => Self::Cancel(*track),
            Self::Again { track, from, now } => Self::Again {
                track: *track,
                from: *from,
                now: *now,
            },
            Self::Quantum(q) => Self::Quantum(*q),
            Self::Habits(h) => Self::Habits(*h),
            Self::Scenes(all) => Self::Scenes(all.clone()),
            Self::Bank(_) | Self::Sweep(_) => return None,
        })
    }
}
