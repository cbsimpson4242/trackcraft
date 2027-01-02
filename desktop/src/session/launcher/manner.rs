// SPDX-License-Identifier: GPL-3.0-or-later
//! How a launch is made. A clip has two sets of settings for that, one for a
//! plain launch and one for a launch with the second way, and a project has a
//! default for each of them. They say when the clip starts, from where it
//! starts, and what happens once whatever launched it is let go.
use super::{Cue, Launcher, Mode, Quantum};
use crate::session::Session;
use serde::{Deserialize, Serialize};

/// Frames for which a clip is heard at least once it was launched by a press,
/// however short that was. A tenth of a second, at the rate of files.
pub const LEAST: u64 = 4_800;

/// From where a launched clip starts to play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Start {
    /// Where its setting “Start at” is.
    #[default]
    Beginning,
    /// At the position of the clip that it replaces.
    Legato,
    /// Where it was when it stopped last.
    Stopped,
    /// Where it would be if it had played with the song all along.
    Step,
}
impl Start {
    pub const ALL: [Self; 4] = [Self::Beginning, Self::Legato, Self::Stopped, Self::Step];
    pub fn name(self) -> &'static str {
        match self {
            Self::Beginning => "Beginning",
            Self::Legato => "Takes over",
            Self::Stopped => "Goes on",
            Self::Step => "In step",
        }
    }
}

/// What follows once the key, button, pad or finger that launched a clip is let
/// go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Release {
    #[default]
    Nothing,
    Stop,
    /// What played on the track before plays again.
    Back,
    /// The next action of the clip, without waiting for its plays.
    Next,
}
impl Release {
    pub const ALL: [Self; 4] = [Self::Nothing, Self::Stop, Self::Back, Self::Next];
    pub fn name(self) -> &'static str {
        match self {
            Self::Nothing => "Nothing",
            Self::Stop => "Stop",
            Self::Back => "Back",
            Self::Next => "Next action",
        }
    }
}

/// The second way to launch. None follows the project, and in the project what
/// the program does by itself: at once, from the beginning, and nothing on
/// letting go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Hand {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quantum: Option<Quantum>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<Start>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<Release>,
}
impl Hand {
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}
pub(super) fn beginning(s: &Start) -> bool {
    *s == Start::Beginning
}
pub(super) fn nothing(r: &Release) -> bool {
    *r == Release::Nothing
}

/// What a project says of both ways, besides the launch grid of the first one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Habits {
    pub start: Start,
    pub release: Release,
    pub other: Hand,
}
/// How one launch of a clip is made, with all defaults filled in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manner {
    pub quantum: Quantum,
    pub start: Start,
    pub release: Release,
    /// The clip plays while it is held, and nothing else was said for letting
    /// go. Let go before it begins it never plays, as in every project before.
    pub gate: bool,
}
impl Manner {
    /// Whether letting go does anything.
    pub fn held(&self) -> bool {
        self.gate || self.release != Release::Nothing
    }
}
impl Habits {
    /// `quantum` is the launch grid of the project.
    pub fn manner(&self, cue: &Cue, second: bool, quantum: Quantum) -> Manner {
        let (q, start, release) = match second {
            false => (cue.quantum, cue.starts(), cue.release),
            true => (cue.other.quantum, cue.other.start, cue.other.release),
        };
        let gate = cue.mode == Mode::Gate && release.is_none();
        let (own, other) = (self.start, &self.other);
        let (grid, from, after) = match second {
            false => (quantum, own, self.release),
            true => (
                other.quantum.unwrap_or(Quantum::Off),
                other.start.unwrap_or_default(),
                other.release.unwrap_or_default(),
            ),
        };
        Manner {
            quantum: q.unwrap_or(grid),
            start: start.unwrap_or(from),
            release: match gate {
                true => Release::Stop,
                false => release.unwrap_or(after),
            },
            gate,
        }
    }
}
impl Cue {
    /// From where the first way starts, if the clip says so.
    pub fn starts(&self) -> Option<Start> {
        self.start.or(self.legato.then_some(Start::Legato))
    }
    /// Set that. The older choice keeps its older word.
    pub fn set_starts(&mut self, start: Option<Start>) {
        self.legato = start == Some(Start::Legato);
        self.start = start.filter(|s| *s != Start::Legato);
    }
}
impl Launcher {
    pub fn habits(&self) -> Habits {
        Habits {
            start: self.start,
            release: self.release,
            other: self.other,
        }
    }
}
impl Session {
    /// How a clip with these settings is launched.
    pub fn manner(&self, cue: &Cue, second: bool) -> Manner {
        let habits = self.launcher.habits();
        habits.manner(cue, second, self.launch_quantum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Clip;

    #[test]
    fn a_clip_says_more_than_the_project_and_that_more_than_the_program() {
        let mut s = Session::default();
        s.set_launch_quantum(Quantum::Bar);
        let plain = Cue::default();
        let first = s.manner(&plain, false);
        assert_eq!(
            (first.quantum, first.start, first.release, first.held()),
            (Quantum::Bar, Start::Beginning, Release::Nothing, false)
        );
        let second = s.manner(&plain, true);
        assert_eq!((second.quantum, second.held()), (Quantum::Off, false));
        s.launcher.start = Start::Step;
        s.launcher.release = Release::Back;
        s.launcher.other.quantum = Some(Quantum::Quarter);
        s.launcher.other.release = Some(Release::Next);
        assert_eq!(s.manner(&plain, false).start, Start::Step);
        assert_eq!(s.manner(&plain, false).release, Release::Back);
        let second = s.manner(&plain, true);
        assert_eq!(
            (second.quantum, second.start, second.release),
            (Quantum::Quarter, Start::Beginning, Release::Next)
        );
        // A clip that plays while it is held does that whatever the project has.
        let gate = Cue {
            mode: Mode::Gate,
            legato: true,
            ..Cue::default()
        };
        for second in [false, true] {
            let m = s.manner(&gate, second);
            assert!(m.gate && m.release == Release::Stop);
        }
        assert_eq!(s.manner(&gate, false).start, Start::Legato);
        let own = Cue {
            release: Some(Release::Nothing),
            ..gate
        };
        assert!(!s.manner(&own, false).held());
        assert!(s.manner(&own, true).gate);
    }
    #[test]
    fn what_is_not_used_is_not_written() {
        let mut c = Clip {
            len: 10,
            ..Clip::default()
        };
        c.set_cue(|q| q.plays = 3);
        let text = serde_json::to_string(&c).unwrap();
        for word in ["release", "other", "\"start\":\""] {
            assert!(!text.contains(word), "{text}");
        }
        for start in Start::ALL.map(Some).into_iter().chain([None]) {
            c.set_cue(|q| q.set_starts(start));
            assert_eq!(c.cue().starts(), start);
            let text = serde_json::to_string(&c).unwrap();
            let back: Clip = serde_json::from_str(&text).unwrap();
            assert_eq!(back, c);
        }
        let text = serde_json::to_string(&Launcher::default()).unwrap();
        for word in ["release", "other", "start"] {
            assert!(!text.contains(word), "{text}");
        }
        assert!(serde_json::from_str::<Hand>("{\"quantum\":\"Bar\"}").is_ok());
        assert!(serde_json::from_str::<Hand>("{\"when\":\"Bar\"}").is_err());
    }
}
