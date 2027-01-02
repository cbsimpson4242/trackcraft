// SPDX-License-Identifier: GPL-3.0-or-later
//! Which display system the program talks to. What is there is looked up once;
//! the choice is made from that alone, so every case can be tested.
use crate::lang::{own, say};
use anyhow::Result;
use std::path::PathBuf;

/// Overrides the setting for one start: `auto`, `wayland` or `x11`.
pub const OVERRIDE: &str = "TRACKCRAFT_DISPLAY";
/// The same for every program that uses SDL. It counts where the setting is
/// automatic.
pub const USUAL: &str = "SDL_VIDEODRIVER";
/// Older ones lay out windows of a fractional scale in ways that were never
/// tried with this program.
pub const SINCE: (u8, u8) = (2, 26);

/// What the user wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wish {
    #[default]
    Auto,
    Wayland,
    X11,
}
impl Wish {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Wayland, Self::X11];
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::Wayland => "Wayland",
            Self::X11 => "X11",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "auto" | "automatic" => Some(Self::Auto),
            "wayland" => Some(Self::Wayland),
            "x11" => Some(Self::X11),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum System {
    Wayland,
    #[default]
    X11,
    /// Another driver of SDL that somebody asked for by name.
    Other(String),
}
impl System {
    /// As SDL calls it.
    pub fn driver(&self) -> &str {
        match self {
            Self::Wayland => "wayland",
            Self::X11 => "x11",
            Self::Other(name) => name,
        }
    }
    pub fn of(driver: &str) -> Self {
        match driver {
            "wayland" => Self::Wayland,
            "x11" => Self::X11,
            name => Self::Other(name.into()),
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Wayland => "Wayland",
            Self::X11 => "X11",
            Self::Other(name) => name,
        }
    }
}
/// How the user logged in, as the session says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Session {
    Wayland,
    X11,
    #[default]
    Unknown,
}

/// Everything the choice depends on.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub session: Session,
    /// A compositor answers.
    pub wayland: bool,
    /// The name of an X display is known.
    pub x11: bool,
    /// Drivers in the SDL library, and its version.
    pub drivers: Vec<String>,
    pub sdl: (u8, u8, u8),
    /// The libraries that OpenGL on Wayland needs.
    pub egl: bool,
    pub setting: Wish,
    pub over: Option<String>,
    pub usual: Option<String>,
}
/// One way to open the windows, and why it is tried.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Try {
    pub system: System,
    pub why: String,
}

impl Facts {
    fn has(&self, driver: &str) -> bool {
        self.drivers.iter().any(|d| d == driver)
    }
    /// Why native Wayland cannot be used, if so.
    pub fn no_wayland(&self) -> Option<String> {
        if !self.wayland {
            return Some(say("no Wayland compositor answers").into());
        }
        if !self.has("wayland") {
            return Some(say("the SDL library here was built without Wayland").into());
        }
        if (self.sdl.0, self.sdl.1) < SINCE {
            let ((a, b, c), (x, y)) = (self.sdl, SINCE);
            return Some(told!("SDL {a}.{b}.{c} is older than {x}.{y}", a, b, c, x, y));
        }
        if !self.egl {
            return Some(say("the EGL libraries for Wayland are missing").into());
        }
        None
    }
    pub fn no_x11(&self) -> Option<String> {
        if !self.has("x11") {
            return Some(say("the SDL library here was built without X11").into());
        }
        (!self.x11).then(|| say("there is no X display").into())
    }
    /// The wish that counts, and who made it.
    fn wish(&self) -> (Wish, &'static str) {
        match self.over.as_deref().and_then(Wish::parse) {
            Some(w) => (w, "asked for by TRACKCRAFT_DISPLAY"),
            None => (self.setting, "chosen in the settings"),
        }
    }
}

/// What to try, the best first. Never empty: if nothing seems to be there, the
/// attempt gives the message that says so.
pub fn plan(f: &Facts) -> Vec<Try> {
    let one = |system, why: String| Try { system, why };
    let (wish, who) = f.wish();
    let (no_wayland, no_x11) = (f.no_wayland(), f.no_x11());
    // Of the two, the one that is asked for goes first even where it does not
    // seem to work, only behind one that does.
    let pair = |first: System, why: String| {
        let (own, rest, beside) = match first {
            System::Wayland => (&no_wayland, &no_x11, System::X11),
            _ => (&no_x11, &no_wayland, System::Wayland),
        };
        match (own, rest) {
            (None, None) => {
                let other = told!("{first} did not work", first = crate::lang::own(first.name()));
                vec![one(first, why), one(beside, other)]
            }
            (None, Some(_)) => vec![one(first, why)],
            (Some(e), None) => vec![one(
                beside,
                told!("{first} is not possible: {e}", first = crate::lang::own(first.name()), e),
            )],
            (Some(e), Some(_)) => {
                let last = told!("{e}, tried all the same", e);
                vec![one(first, last.clone()), one(beside, last)]
            }
        }
    };
    match wish {
        Wish::Wayland => return pair(System::Wayland, who.into()),
        Wish::X11 => return pair(System::X11, who.into()),
        Wish::Auto => {}
    }
    // SDL takes a list. An empty name is none.
    let named = f.usual.iter().flat_map(|u| u.split(','));
    let named: Vec<_> = named.map(str::trim).filter(|n| !n.is_empty()).collect();
    if let Some(first) = named.first() {
        let why = told!("asked for by {USUAL}", USUAL);
        return match System::of(first) {
            System::Other(name) => {
                let mut all = vec![one(System::Other(name.clone()), why)];
                all.extend(plan(&Facts {
                    usual: None,
                    ..f.clone()
                }));
                for t in &mut all[1..] {
                    t.why = told!("{name} did not work", name);
                }
                all
            }
            system => pair(system, why),
        };
    }
    match f.session {
        Session::Wayland => pair(System::Wayland, say("this is a Wayland session").into()),
        Session::X11 if no_x11.is_none() => pair(System::X11, say("this is an X11 session").into()),
        _ if f.wayland => pair(System::Wayland, say("a Wayland compositor answers").into()),
        _ => pair(System::X11, say("no Wayland compositor answers").into()),
    }
}

/// What came of the attempts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub system: System,
    pub why: String,
    /// What was tried before it, and what it said.
    pub failed: Vec<(System, String)>,
}
/// Go through the plan until one works. An error tells of every attempt.
pub fn first<T>(
    plan: Vec<Try>,
    mut open: impl FnMut(&System) -> Result<T>,
) -> Result<(T, Outcome)> {
    let mut failed: Vec<(System, String)> = vec![];
    for t in plan {
        match open(&t.system) {
            Ok(done) => {
                let why = match failed.last() {
                    Some((s, e)) => told!("{what} did not open a window: {e}", what = own(s.name()), e),
                    None => t.why,
                };

                return Ok((
                    done,
                    Outcome {
                        system: t.system,
                        why,
                        failed,
                    },
                ));
            }
            Err(e) => failed.push((t.system, told!("{e:#}", e))),
        }
    }
    let all = failed.iter().map(|(s, e)| told!("{what}: {e}", what = own(s.name()), e));
    let all: Vec<_> = all.collect();
    Err(anyhow!("No window can be opened.\n{all}", all = all.join("\n")))
}

fn text(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}
/// The session as the environment tells it.
pub fn session() -> Session {
    match text("XDG_SESSION_TYPE").as_deref() {
        Some("wayland") => Session::Wayland,
        Some("x11") => Session::X11,
        _ => Session::Unknown,
    }
}
/// Whether an X server is there for programs that need one. A local one has a
/// socket; asking it anything could start one that waits to be needed.
pub fn x_server() -> bool {
    let Some(name) = text("DISPLAY") else {
        return false;
    };
    match local(&name) {
        Some(socket) => socket.exists(),
        None => true,
    }
}
/// The socket of a local display such as `:1.0`. One of another computer has
/// none.
fn local(name: &str) -> Option<PathBuf> {
    let rest = name.strip_prefix("unix").unwrap_or(name);
    let number = rest.strip_prefix(':')?.split('.').next()?;
    let number: u32 = number.parse().ok()?;
    Some(format!("/tmp/.X11-unix/X{number}").into())
}
/// Look at what is there.
pub fn facts(setting: Wish, wayland: bool, egl: bool) -> Facts {
    let v = sdl2::version::version();
    Facts {
        session: session(),
        wayland,
        x11: text("DISPLAY").is_some(),
        drivers: sdl2::video::drivers().map(String::from).collect(),
        sdl: (v.major, v.minor, v.patch),
        egl,
        setting,
        over: text(OVERRIDE),
        usual: text(USUAL),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Facts {
        Facts {
            session: Session::Wayland,
            wayland: true,
            x11: true,
            drivers: vec!["x11".into(), "wayland".into(), "dummy".into()],
            sdl: (2, 32, 10),
            egl: true,
            ..Facts::default()
        }
    }
    fn order(f: &Facts) -> Vec<String> {
        let names = plan(f).into_iter();
        names.map(|t| t.system.driver().to_string()).collect()
    }

    /// Every session, setting and set of things that are there or missing.
    #[test]
    fn every_combination_has_a_first_choice_that_can_work() {
        let mut seen = 0;
        for session in [Session::Wayland, Session::X11, Session::Unknown] {
            for setting in Wish::ALL {
                for bits in 0..32u8 {
                    let on = |n: u8| bits & 1 << n != 0;
                    let mut drivers = vec!["dummy".to_string()];
                    drivers.extend(on(0).then(|| "x11".into()));
                    drivers.extend(on(1).then(|| "wayland".into()));
                    let f = Facts {
                        session,
                        setting,
                        drivers,
                        wayland: on(2),
                        x11: on(3),
                        egl: on(4),
                        ..all()
                    };
                    let got = order(&f);
                    let (w, x) = (f.no_wayland().is_none(), f.no_x11().is_none());
                    assert_eq!(w, on(1) && on(2) && on(4));
                    assert_eq!(x, on(0) && on(3));
                    let want: &[&str] = match (w, x) {
                        (true, false) => &["wayland"],
                        (false, true) => &["x11"],
                        (true, true) => match (setting, session) {
                            (Wish::X11, _) | (Wish::Auto, Session::X11) => &["x11", "wayland"],
                            _ => &["wayland", "x11"],
                        },
                        // Nothing will do, and both are asked for the reason.
                        (false, false) => {
                            assert_eq!(got.len(), 2, "{f:?}");
                            seen += 1;
                            continue;
                        }
                    };
                    assert_eq!(got, want, "{f:?}");
                    assert!(plan(&f).iter().all(|t| !t.why.is_empty()));
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 3 * 3 * 32);
    }

    #[test]
    fn who_asked_for_it_and_what_is_missing_are_told() {
        let why = |f: &Facts| plan(f)[0].why.clone();
        assert_eq!(why(&all()), "this is a Wayland session");
        let set = |setting| Facts { setting, ..all() };
        assert_eq!(why(&set(Wish::X11)), "chosen in the settings");
        // The variable of the program goes before the setting, that of SDL
        // only before the automatic choice.
        let both = Facts {
            over: Some("X11".into()),
            usual: Some("wayland".into()),
            ..set(Wish::Wayland)
        };
        assert_eq!((order(&both), why(&both).as_str()), {
            let names = vec!["x11".to_string(), "wayland".into()];
            (names, "asked for by TRACKCRAFT_DISPLAY")
        });
        let usual = |text: &str, setting| Facts {
            usual: Some(text.into()),
            ..set(setting)
        };
        assert_eq!(order(&usual("x11", Wish::Auto)), ["x11", "wayland"]);
        assert_eq!(
            why(&usual("x11", Wish::Auto)),
            "asked for by SDL_VIDEODRIVER"
        );
        assert_eq!(order(&usual("x11", Wish::Wayland)), ["wayland", "x11"]);
        assert_eq!(
            order(&usual("dummy", Wish::Auto)),
            ["dummy", "wayland", "x11"]
        );
        assert_eq!(order(&usual(" , ", Wish::Auto)), ["wayland", "x11"]);
        // Nonsense is no wish.
        let odd = Facts {
            over: Some("sideways".into()),
            ..all()
        };
        assert_eq!(order(&odd), ["wayland", "x11"]);
        let old = Facts {
            sdl: (2, 0, 20),
            ..set(Wish::Wayland)
        };
        assert_eq!(order(&old), ["x11"]);
        assert!(why(&old).contains("SDL 2.0.20 is older than 2.26"));
        let none = Facts {
            wayland: false,
            ..set(Wish::Wayland)
        };
        assert!(why(&none).contains("no Wayland compositor answers"));
    }

    #[test]
    fn what_fails_gives_way_to_the_other_and_is_told() -> Result<()> {
        let mut tried = vec![];
        let (n, out) = first(plan(&all()), |s| {
            tried.push(s.clone());
            match s {
                System::Wayland => Err(anyhow!("no OpenGL there")),
                _ => Ok(7),
            }
        })?;
        assert_eq!((n, tried), (7, vec![System::Wayland, System::X11]));
        assert_eq!(out.system, System::X11);
        assert_eq!(out.why, "Wayland did not open a window: no OpenGL there");
        assert_eq!(out.failed, [(System::Wayland, "no OpenGL there".into())]);
        // The first one that works ends it.
        let (_, out) = first(plan(&all()), |_| Ok(()))?;
        assert_eq!((out.system, out.failed.len()), (System::Wayland, 0));
        // Nothing works: the message has all of it.
        let e = first(plan(&all()), |s| -> Result<()> {
            Err(anyhow!("{} is broken", s.driver()))
        });
        let e = format!("{:#}", e.unwrap_err());
        assert!(e.contains("Wayland: wayland is broken") && e.contains("X11: x11 is broken"));
        Ok(())
    }

    #[test]
    fn a_local_display_has_a_socket() {
        let at = |n: &str| local(n).map(|p| p.display().to_string());
        assert_eq!(at(":7").unwrap(), "/tmp/.X11-unix/X7");
        assert_eq!(at("unix:12.0").unwrap(), "/tmp/.X11-unix/X12");
        assert_eq!(at("elsewhere:10.0"), None);
        assert_eq!(at(":"), None);
    }
}
