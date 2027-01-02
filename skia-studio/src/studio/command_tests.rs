// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::automation::{Owner, Param},
    studio::{shell_tests, strands::Key as Strand},
};
use crate::{
    audio::{
        instruments::{factory, Kind, KNOBS},
        modular,
        sound::{picture, Kind as Kinds, Module},
    },
    session::{launcher::Mode as Launch, Clip as Region},
};
use crate::{
    bridge::{Spot, Tab as Page},
    studio::{
        controls::Sheet,
        keymap::{brief, refuse, Bound, Clash, CTRL, MOST},
        palette::{score, Mode, BUTTONS},
    },
};
use sdl2::keyboard::{Keycode as K, Mod};

/// Key handling as it was before the registry, word for word. The registry
/// must give the same answers for every key it had one for.
mod before {
    use super::{clip, Clips, Curves as CurveKey, Nodes, Note as Key, Piece as CurvePart, Points};
    use crate::bridge::Action;
    use sdl2::keyboard::{Keycode as K, Mod};
    pub fn shortcut(k: K, m: Mod) -> Option<Action> {
        use Action::*;
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        Some(match (ctrl, k) {
            (true, K::N) => New,
            (true, K::I | K::O) => Browse,
            (false, K::R) => Record,
            (false, K::TAB) => Focus(if shift { -1 } else { 1 }),
            (false, K::RETURN | K::KP_ENTER) => Activate(if shift { -1 } else { 1 }),
            (false, K::F1) => Tab(crate::bridge::Tab::Tools(0)),
            (false, K::F2) => Tab(crate::bridge::Tab::Tools(1)),
            (false, K::F3) => Tab(crate::bridge::Tab::Tools(2)),
            (false, K::F4) => Tab(crate::bridge::Tab::Tools(3)),
            (false, K::F5) => Tab(crate::bridge::Tab::Tools(9)),
            (false, K::F6) => Tab(crate::bridge::Tab::Mixer),
            (false, K::F7) => Tab(crate::bridge::Tab::Tools(6)),
            (false, K::F8) => Tab(crate::bridge::Tab::Tools(7)),
            (false, K::F10) => Tab(crate::bridge::Tab::Tools(9)),
            (false, K::F11) => Tab(crate::bridge::Tab::Tools(10)),
            (false, K::F12) => Tab(crate::bridge::Tab::Tools(11)),
            (false, K::F9) => Tab(crate::bridge::Tab::Tools(8)),
            (true, K::S) => Save,
            (true, K::E) => Export,
            (true, K::Z) if shift => Redo,
            (true, K::Z) => Undo,
            (true, K::Y) => Redo,
            (true, K::D) => Duplicate,
            (false, K::SPACE) => Play,
            (false, K::HOME) => Stop,
            (false, K::L) => Loop,
            (false, K::S) => Split,
            (false, K::G) => Snap,
            (false, K::A) => Auto(CurvePart::Focused),
            (false, K::F) => Fit,
            (false, K::DELETE | K::BACKSPACE) => Delete,
            (false, K::NUM_1) => Tab(crate::bridge::Tab::Devices),
            (false, K::NUM_2) => Tab(crate::bridge::Tab::Mixer),
            (false, K::NUM_3) => Tab(crate::bridge::Tab::Notes),
            (_, K::MINUS) => ZoomOut,
            (_, K::EQUALS | K::PLUS) => ZoomIn,
            (_, K::LEFT) => Previous,
            (_, K::RIGHT) => Next,
            (_, K::UP) => ScrollUp,
            (_, K::DOWN) => ScrollDown,
            _ => return None,
        })
    }
    /// Piano roll keys, tried before the shortcuts above while notes are shown.
    /// Transport, file, undo and page keys keep their usual meaning.
    /// Plain arrows move the note cursor, Shift selects, Ctrl moves notes and Alt
    /// shapes them. Adding Shift to Ctrl or Alt makes a fine step or an octave.
    pub fn roll_key(k: K, m: Mod) -> Option<Key> {
        use crate::studio::Change::*;
        use Key::*;
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        let alt = m.intersects(Mod::LALTMOD | Mod::RALTMOD);
        let (dx, dy) = match k {
            K::LEFT => (-1, 0),
            K::RIGHT => (1, 0),
            K::UP => (0, 1),
            K::DOWN => (0, -1),
            K::PAGEUP => (0, 12),
            K::PAGEDOWN => (0, -12),
            _ => (0, 0),
        };
        let arrow = matches!(k, K::LEFT | K::RIGHT | K::UP | K::DOWN);
        let page = matches!(k, K::PAGEUP | K::PAGEDOWN);
        Some(match (ctrl, alt, shift) {
            (false, false, false) if arrow || page => Cursor(dx, dy),
            (false, false, true) if arrow || page => Extend(dx, dy),
            (true, false, false) if page => Scroll(-3 * dy.signum(), 0),
            (false, true, false) if page => Scroll(0, dy.signum() * 6),
            (true, false, _) if arrow && dx != 0 => {
                if shift {
                    NudgeFine(dx)
                } else {
                    Nudge(dx)
                }
            }
            (true, false, _) if arrow => Transpose(if shift { dy * 12 } else { dy }),
            (false, true, _) if arrow && dx != 0 => {
                if shift {
                    LengthFine(dx)
                } else {
                    Length(dx)
                }
            }
            (false, true, _) if arrow => Velocity(if shift { dy } else { dy * 8 }),
            (true, false, false) => match k {
                K::A => All,
                K::C => Copy,
                K::X => Cut,
                K::V => Paste,
                K::D => Duplicate,
                K::HOME => Edge(false),
                K::END => Edge(true),
                K::MINUS | K::KP_MINUS => Height(-1),
                K::EQUALS | K::PLUS | K::KP_PLUS => Height(1),
                _ => return None,
            },
            (true, false, true) => match k {
                K::EQUALS | K::PLUS => Height(1),
                _ => return None,
            },
            (false, false, _) => match k {
                K::TAB => Pick(if shift { -1 } else { 1 }),
                K::N => Join(if shift { -1 } else { 1 }),
                K::RETURN | K::KP_ENTER if shift => Toggle,
                K::RETURN | K::KP_ENTER => Insert,
                K::DELETE | K::BACKSPACE => Delete,
                K::ESCAPE => Escape,
                K::Q => Quantize(!shift, shift),
                K::V => Ramp,
                K::LEFTBRACKET => Grid(-1),
                K::RIGHTBRACKET => Grid(1),
                K::T => Tool,
                K::P if shift => Audition,
                K::P => Listen,
                K::J => Locate,
                K::H => Help,
                K::F => Fit,
                K::M if !shift => Operate(Mute),
                K::C => Operate(Chance(if shift { 1 } else { -1 })),
                K::E => Operate(Repeats(if shift { -1 } else { 1 })),
                K::O => Operate(When(if shift { -1 } else { 1 })),
                K::I if shift => Effects,
                K::I => Operators,
                K::MINUS | K::KP_MINUS => Zoom(-1),
                K::EQUALS | K::PLUS | K::KP_PLUS => Zoom(1),
                _ => return None,
            },
            (false, true, false) if k == K::Q => Quantize(true, true),
            _ => return None,
        })
    }
    /// Launcher keys, tried before the shortcuts above while its grid is shown.
    /// Plain arrows move the focus and Alt moves the slot or scene under it.
    /// Transport, file, undo and page keys keep their usual meaning.
    pub fn grid_key(k: K, m: Mod) -> Option<Clips> {
        use crate::studio::launch::Key;
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        let alt = m.intersects(Mod::LALTMOD | Mod::RALTMOD);
        let arrow = match k {
            K::LEFT => Some((-1, 0)),
            K::RIGHT => Some((1, 0)),
            K::UP => Some((0, -1)),
            K::DOWN => Some((0, 1)),
            _ => None,
        };
        let step = if shift { -1 } else { 1 };
        Some(match (ctrl, alt, arrow) {
            (false, false, Some((x, y))) => Key::Move(x, y),
            (false, true, Some((x, y))) => Key::Carry(x, y),
            (true, false, _) => match k {
                K::C => Key::Copy,
                K::X => Key::Cut,
                K::V => Key::Paste,
                K::D => Key::Duplicate,
                K::HOME => Key::Edge(false),
                K::END => Key::Edge(true),
                _ => return None,
            },
            (false, false, None) => match k {
                K::PAGEUP if shift => Key::Page(-1, 0),
                K::PAGEDOWN if shift => Key::Page(1, 0),
                K::PAGEUP => Key::Page(0, -1),
                K::PAGEDOWN => Key::Page(0, 1),
                K::TAB => Key::Tab(step),
                K::RETURN | K::KP_ENTER => Key::Enter(shift),
                K::DELETE | K::BACKSPACE => Key::Delete,
                K::INSERT => Key::Insert(shift),
                K::ESCAPE => Key::Escape,
                K::N => Key::Name,
                K::C => Key::Color(step),
                K::X => Key::Stop(shift),
                K::B => Key::Back(shift),
                K::A => Key::Arm,
                K::P => Key::Arrange,
                K::I => Key::Pin,
                K::O => Key::Overdub,
                K::H => Key::Help,
                _ => return None,
            },
            _ => return None,
        })
    }
    /// Keys of the automation page, tried before the shortcuts above. `typing`
    /// is set while they filter its list of parameters.
    pub fn curve_key(k: K, m: Mod, typing: bool) -> Option<CurveKey> {
        use CurveKey::*;
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        let alt = m.intersects(Mod::LALTMOD | Mod::RALTMOD);
        let sign = if shift { -1 } else { 1 };
        match k {
            K::TAB if !ctrl && !alt => return Some(Focus(sign)),
            K::RETURN | K::KP_ENTER if !ctrl && !alt => return Some(Adjust(sign)),
            K::ESCAPE => return Some(Escape),
            K::PAGEUP | K::PAGEDOWN => {
                let d = if k == K::PAGEUP { -1 } else { 1 };
                return Some(match (ctrl, typing) {
                    (true, _) => Owner(d),
                    (false, true) => Lane(d * 8),
                    (false, false) => Lane(d),
                });
            }
            _ => {}
        }
        if typing {
            return match k {
                K::UP => Some(Lane(-1)),
                K::DOWN => Some(Lane(1)),
                K::BACKSPACE => Some(Erase),
                // Page keys still leave.
                _ if ctrl || (i32::from(K::F1)..=i32::from(K::F12)).contains(&k.into()) => None,
                _ => Some(Typed),
            };
        }
        let d = match k {
            K::LEFT | K::DOWN => -1,
            K::RIGHT | K::UP => 1,
            _ => 0,
        };
        let across = matches!(k, K::LEFT | K::RIGHT);
        Some(match (ctrl, alt, shift) {
            (false, false, false) if across => Step(d),
            (false, false, true) if across => Extend(d),
            (true, false, false) if across => Shift(d),
            (true, false, true) if across => ShiftFine(d),
            (false, true, _) if across => Stretch(d),
            (false, false, false) if d != 0 => Raise(d),
            (false, false, true) if d != 0 => RaiseFine(d),
            (true, false, _) if d != 0 => Grow(d),
            (false, true, _) if d != 0 => Bend(d),
            (true, false, false) => match k {
                K::A => All,
                K::C => Copy,
                K::X => Cut,
                K::V => Paste,
                _ => return None,
            },
            (false, false, _) => match k {
                K::N | K::INSERT => Insert,
                K::DELETE | K::BACKSPACE => Delete,
                K::A => Choose,
                K::LEFTBRACKET => Scroll(-1),
                K::RIGHTBRACKET => Scroll(1),
                _ => return None,
            },
            _ => return None,
        })
    }
    /// Keys for the audio clip editor, tried first while it is shown. Transport,
    /// file, undo and page keys keep their usual meaning. Plain arrows move the
    /// cursor, Shift marks a region, Ctrl moves what is selected and Alt trims.
    pub fn wave_key(k: K, m: Mod) -> Option<clip::Key> {
        use clip::{Key::*, Knob, Slices};
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        let alt = m.intersects(Mod::LALTMOD | Mod::RALTMOD);
        let (dx, dy) = match k {
            K::LEFT => (-1, 0),
            K::RIGHT => (1, 0),
            K::UP => (0, 1),
            K::DOWN => (0, -1),
            _ => (0, 0),
        };
        let back = if shift { -1 } else { 1 };
        let cut = match (shift, alt) {
            (true, _) => Slices::Markers,
            (_, true) => Slices::Grid,
            _ => Slices::Onsets,
        };
        Some(match (ctrl, alt) {
            (false, false) if dx != 0 && shift => Extend(dx),
            (false, false) if dx != 0 => Cursor(dx),
            (false, false) if dy != 0 => Level(dy, shift),
            (true, false) if dx != 0 => Nudge(dx, shift),
            (true, false) if dy != 0 => Knob(Knob::Pitch, dy, shift),
            (false, true) if dx != 0 => Trim(shift, dx),
            (false, true) if dy != 0 => Knob(Knob::Gain, dy, shift),
            (true, false) if !shift => match k {
                K::HOME => Edge(false),
                K::END => Edge(true),
                _ => return None,
            },
            (false, true) => match k {
                K::C => Slice(cut),
                K::K => Kit(cut),
                _ => return None,
            },
            (false, false) => match k {
                K::TAB => Pick(back),
                K::N => Onset(back),
                K::RETURN | K::KP_ENTER => Add,
                K::DELETE | K::BACKSPACE => Remove,
                K::ESCAPE => Escape,
                K::E => Lane(back),
                K::M => Mode(back),
                K::A => Option(back),
                K::O => Knob(Knob::Sense, back, false),
                K::COMMA => Knob(Knob::Pan, -1, false),
                K::PERIOD => Knob(Knob::Pan, 1, false),
                K::SEMICOLON => Knob(Knob::Strength, -1, false),
                K::QUOTE => Knob(Knob::Strength, 1, false),
                K::LEFTBRACKET => Grid(-1),
                K::RIGHTBRACKET => Grid(1),
                K::Q => Quantize,
                K::W if shift => Fit,
                K::W => Follow,
                K::C => Slice(cut),
                K::K => Kit(cut),
                K::V => Reverse,
                K::Z => Normalize(shift),
                K::P => Loop,
                K::J => Locate,
                K::X if shift => Next,
                K::X => Consolidate,
                K::U => Crop,
                K::PAGEUP => Scroll(-1),
                K::PAGEDOWN => Scroll(1),
                K::F => Whole,
                K::H => Help,
                K::MINUS | K::KP_MINUS => Zoom(-1),
                K::EQUALS | K::PLUS | K::KP_PLUS => Zoom(1),
                _ => return None,
            },
            _ => return None,
        })
    }
    /// Arrows and zoom keys while a graph can be edited, and Shift with the
    /// arrows on the Devices tab. `row` is that tab. None leaves a key its
    /// usual meaning. It was asked with what `shortcut` gave.
    pub fn device_key(k: K, m: Mod, row: bool) -> Option<Points> {
        use Action::*;
        let a = shortcut(k, m)?;
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        if row {
            return match a {
                Previous if shift => Some(Points::Row(-1)),
                Next if shift => Some(Points::Row(1)),
                _ => None,
            };
        }
        Some(match a {
            Previous | Next if ctrl => Points::Point(if a == Next { 1 } else { -1 }),
            Previous => Points::Across(-1, shift),
            Next => Points::Across(1, shift),
            ScrollUp => Points::Up(1, shift),
            ScrollDown => Points::Up(-1, shift),
            ZoomIn => Points::Wide(1, shift),
            ZoomOut => Points::Wide(-1, shift),
            _ => return None,
        })
    }
    /// Plain arrows move the focus, Ctrl moves nodes and Alt turns settings.
    /// Transport, file, undo and page keys keep their usual meaning. `typing` is
    /// true while a list with a text field is open.
    pub fn patch_key(k: K, m: Mod, typing: bool) -> Option<Nodes> {
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        let alt = m.intersects(Mod::LALTMOD | Mod::RALTMOD);
        if typing {
            return Some(match k {
                K::UP => Nodes::Pick(-1),
                K::DOWN => Nodes::Pick(1),
                K::PAGEUP => Nodes::Pick(-8),
                K::PAGEDOWN => Nodes::Pick(8),
                K::TAB => Nodes::Pick(if shift { -1 } else { 1 }),
                K::RETURN | K::KP_ENTER => Nodes::Accept(shift),
                K::BACKSPACE => Nodes::Erase,
                K::ESCAPE => Nodes::Escape,
                _ => return None,
            });
        }
        let arrow = match k {
            K::LEFT => Some((-1, 0)),
            K::RIGHT => Some((1, 0)),
            K::UP => Some((0, -1)),
            K::DOWN => Some((0, 1)),
            _ => None,
        };
        let step = if shift { -1 } else { 1 };
        Some(match (ctrl, alt, arrow) {
            (false, false, Some((x, y))) if shift => Nodes::Extend(x, y),
            (false, false, Some((x, y))) => Nodes::Move(x, y),
            (true, false, Some((x, y))) => {
                let n = if shift { 4 } else { 1 };
                Nodes::Nudge(x * n, y * n)
            }
            (false, true, Some((x, y))) => Nodes::Adjust(x - y, shift),
            (true, false, None) => match k {
                K::A => Nodes::All,
                K::C => Nodes::Copy,
                K::X => Nodes::Cut,
                K::V => Nodes::Paste,
                K::D => Nodes::Duplicate,
                _ => return None,
            },
            (false, false, None) => match k {
                K::TAB => Nodes::Tab(step),
                K::RETURN | K::KP_ENTER if shift => Nodes::Toggle,
                K::RETURN | K::KP_ENTER => Nodes::Enter,
                K::DELETE | K::BACKSPACE => Nodes::Delete,
                K::ESCAPE => Nodes::Escape,
                K::A | K::INSERT => Nodes::Add,
                K::B => Nodes::Power,
                K::X => Nodes::Unplug,
                K::C => Nodes::NextCable,
                K::P if shift => Nodes::Save,
                K::P => Nodes::Load,
                K::W => Nodes::Record,
                K::N => Nodes::Rename,
                K::T => Nodes::Settings,
                K::O => Nodes::Full,
                K::V => Nodes::List,
                K::H => Nodes::Help,
                K::F => Nodes::Fit,
                K::NUM_0 | K::KP_0 => Nodes::Reset,
                K::MINUS | K::KP_MINUS => Nodes::Zoom(-1),
                K::EQUALS | K::PLUS | K::KP_PLUS => Nodes::Zoom(1),
                K::PAGEUP if shift => Nodes::Pan(-1, 0),
                K::PAGEDOWN if shift => Nodes::Pan(1, 0),
                K::PAGEUP => Nodes::Pan(0, -1),
                K::PAGEDOWN => Nodes::Pan(0, 1),
                _ => return None,
            },
            _ => return None,
        })
    }
    /// The chain of checks around both tables.
    pub fn special(k: K, m: Mod) -> Option<&'static str> {
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        let alt = m.intersects(Mod::LALTMOD | Mod::RALTMOD);
        Some(if ctrl && shift && k == K::B {
            "track.bounce"
        } else if ctrl && shift && k == K::E {
            "file.export-options"
        } else if ctrl && k == K::F4 {
            "go.note-effects"
        } else if shift && k == K::F4 {
            // Came with the instrument pages. It opened the MIDI page before.
            "go.instrument"
        } else if shift && !ctrl && !alt && k == K::F1 {
            // Came with the help. Shift made no difference to these two before.
            "help.focus"
        } else if shift && !ctrl && !alt && k == K::F8 {
            "help.manual"
        } else if ctrl && k == K::F6 {
            "go.routing"
        } else if ctrl && k == K::B {
            "file.library"
        } else if ctrl && shift && k == K::S {
            "file.save-as"
        } else if ctrl && k == K::F2 {
            if shift {
                "file.rename-project"
            } else {
                "track.rename"
            }
        } else {
            return None;
        })
    }
}

fn every_key() -> Vec<K> {
    let plain = (0x20..0x7f).filter(|c| !(b'A' as i32..=b'Z' as i32).contains(c));
    let coded = (4..=231).map(|c| c | 1 << 30);
    let mut all: Vec<_> = plain
        .chain([8, 9, 13, 27, 127, 0xe4])
        .chain(coded)
        .collect();
    all.dedup();
    all.into_iter().filter_map(K::from_i32).collect()
}
fn mods(bits: u8) -> Mod {
    let mut m = Mod::NUMMOD;
    for (bit, x) in [
        (SHIFT, Mod::RSHIFTMOD),
        (CTRL, Mod::LCTRLMOD),
        (ALT, Mod::LALTMOD),
    ] {
        if bits & bit != 0 {
            m |= x;
        }
    }
    m
}
fn chord(s: &str) -> Chord {
    Chord::parse(s).unwrap()
}
fn id(i: usize) -> &'static str {
    &registry().list[i].id
}
/// Runs a test on as much stack as the program has. A `Studio` takes 46 kB, and
/// without optimization a function keeps several copies of every one that it
/// makes. A long test that makes many so needs more than the 2 MB of a test's
/// thread: one took almost 3 MB, of which 1.7 MB were for its own copies.
pub fn with_room(test: fn() -> Result<()>) -> Result<()> {
    let thread = std::thread::Builder::new().stack_size(8 << 20);
    let done = thread.spawn(test)?.join();
    done.unwrap_or_else(|why| std::panic::resume_unwind(why))
}
/// The demo song, made once for each test.
fn fresh() -> Result<Studio> {
    thread_local!(static DEMO: std::cell::RefCell<Option<Session>> = const { std::cell::RefCell::new(None) });
    DEMO.with_borrow_mut(|demo| {
        if demo.is_none() {
            *demo = Some(super::super::demo()?);
        }
        Ok(Studio::from_session(demo.clone().unwrap(), "Demo".into()))
    })
}
fn on(page: usize) -> Result<Studio> {
    let mut a = fresh()?;
    a.action(Tab(Page::Tools(page)))?;
    a.refresh_tools(740.);
    Ok(a)
}
/// An instrument of the collection on the first track, with its pages open.
fn playing(kind: Kind) -> Result<Studio> {
    let mut a = fresh()?;
    let mut seq = a.now.session.tracks[0].sequence()?;
    seq.play_with(factory(kind).swap_remove(0));
    a.now.session.reinstrument(0, seq, vec![])?;
    a.desk.height = 740.;
    a.open_instrument()?;
    a.refresh_tools(740.);
    assert_eq!(a.sheet(), Some(Sheet::Instrument));
    Ok(a)
}
/// Build the synth of parts from other types: the first of each list, the
/// second of each and so on.
fn build(a: &mut Studio, n: usize) -> Result<()> {
    let mut seq = a.now.session.tracks[0].sequence()?;
    let patch = seq.patch.as_mut().unwrap();
    for id in [
        "osc.type",
        "filter.type",
        "filter_form.type",
        "amp_form.type",
    ] {
        let layout = patch.kind.layout();
        let most = layout.param(layout.find(id).unwrap()).max;
        assert!(patch.set(id, (n as f32).min(most)));
    }
    // Behind the types come the oscillators that stand in place of one.
    assert!(patch.set("more.type", n.saturating_sub(6) as f32));
    a.now.session.reinstrument(0, seq, vec![])?;
    a.refresh_tools(740.);
    Ok(())
}
/// Give the first pad of a drum machine another sound.
fn sound(a: &mut Studio, engine: usize) -> Result<()> {
    let mut seq = a.now.session.tracks[0].sequence()?;
    let patch = seq.patch.as_mut().unwrap();
    assert!(patch.set("pad01.engine", engine as f32));
    a.now.session.reinstrument(0, seq, vec![])?;
    a.refresh_tools(740.);
    Ok(())
}
/// The editor of the first audio clip.
fn audio() -> Result<Studio> {
    let mut a = fresh()?;
    let plays = |t: &session::Track| t.sequence().is_err();
    let i = a.now.session.tracks.iter().position(plays);
    a.show_track(i.expect("an audio track"))?;
    a.action(Tab(Page::Notes))?;
    // Onsets arrive from the background.
    for _ in 0..5_000 {
        a.tick()?;
        if a.wave.listened() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(a.layers()[0], Context::Audio);
    Ok(a)
}
/// The device page with an equalizer on the first track.
fn graph() -> Result<Studio> {
    let mut a = fresh()?;
    let p = &mut a.now.session.tracks[0].lane.sound;
    p.enabled = true;
    p.insert(None, Module::new(Kinds::EqPlus))?;
    a.open_device(0)?;
    a.refresh_tools(740.);
    a.device_tick();
    assert_eq!(a.layers()[0], Context::Device);
    Ok(a)
}
/// An instrument container on the first track, with its page open.
fn contained(kind: session::rig::Kind) -> Result<Studio> {
    let mut a = match kind == session::rig::Kind::Pads {
        true => playing(Kind::Drums)?,
        false => fresh()?,
    };
    // Not printed anew, as nobody listens and this is done very often.
    let t = &mut a.now.session.tracks[0];
    t.lane.sequence = Some(t.sequence()?);
    t.lane.notes.clear();
    if kind.beside() {
        t.add_rig(Default::default(), kind, 0)?;
    } else {
        t.enclose(kind)?;
    }
    a.desk.height = 740.;
    a.open_container()?;
    a.refresh_tools(740.);
    assert_eq!(a.sheet(), Some(Sheet::Container));
    Ok(a)
}
fn notes() -> Result<Studio> {
    let mut a = fresh()?;
    a.action(Tab(Page::Notes))?;
    a.roll_sync();
    assert!(a.roll_ready());
    Ok(a)
}

/// Keys of the help that work everywhere, also while a list takes text.
fn helping(id: &str) -> bool {
    [
        "help.focus",
        "help.manual",
        "help.keys",
        "help.tour-next",
        "help.tour-back",
        "help.tour-leave",
    ]
    .contains(&id)
}
/// Actions that came with projects in tabs, folders, markers and layouts. They
/// use keys that did nothing before.
fn later(id: &str) -> bool {
    if helping(id) {
        return true;
    }
    let groups = [
        "project.",
        "marker.",
        "track.",
        "view.",
        "bounce.",
        "master.",
        "record.",
        "launcher.record",
        "launcher.mark",
        "launcher.takes",
        "plugin.",
        "tempo.",
        "meter.",
        "cue.",
        "fade.",
        "rest.",
        "comment.",
        "lanes.",
        "launcher.rest",
        "launcher.comment",
        "browser.",
        "preset.",
        "nest.",
        "window.",
        "display.",
        "clips.",
        "sync.",
        "tool.",
        "snap.",
        "range.",
        "layers.",
        "select.",
        "notes.same-",
        "automation.range-",
        "text.add",
    ];
    // The canvas has learned more, on letters that did nothing there.
    let canvas = [
        "patch.insert",
        "patch.swap",
        "patch.text",
        "patch.frame",
        "patch.follow-key",
        "patch.next-mark",
        "patch.previous-mark",
        "patch.home",
        "patch.follow-cable",
    ];
    // The audio device and its monitors.
    let device = [
        "go.audio",
        "audio.dim",
        "audio.mono",
        "audio.second",
        "audio.phones",
        "file.export-live",
    ];
    groups.iter().any(|g| id.starts_with(g))
        || device.contains(&id)
        || [
            "edit.history",
            "file.new",
            "control.learn-last",
            "go.cue",
            "notes.steps",
            "instrument.patch",
            "audio.waves",
            "notes.next-clip",
            "notes.previous-clip",
            "notes.all-clips",
            "launcher.edit",
            "launcher.link",
            "launcher.unlink",
        ]
        .contains(&id)
        || canvas.contains(&id)
}
#[test]
fn every_earlier_key_still_does_the_same_in_the_same_place() -> Result<()> {
    with_room(press_every_earlier_key)
}
fn press_every_earlier_key() -> Result<()> {
    let mut checked = 0;
    for place in [
        "devices",
        "sheet",
        "notes",
        "launcher",
        "curve",
        "chooser",
        "audio",
        "instrument",
        "device",
        "canvas",
        "modules",
        "patch rows",
    ] {
        let a = match place {
            "devices" => fresh()?,
            "sheet" => on(2)?,
            "notes" => notes()?,
            "launcher" => on(9)?,
            "instrument" => playing(Kind::Polysynth)?,
            "audio" => audio()?,
            "device" => graph()?,
            "canvas" => on(11)?,
            "modules" => {
                let mut a = on(11)?;
                a.patch_key(Nodes::Add, false)?;
                assert!(a.typing());
                a
            }
            "patch rows" => {
                let mut a = on(11)?;
                a.patch_key(Nodes::List, false)?;
                a
            }
            "chooser" => {
                let mut a = on(10)?;
                a.curve_key(Curves::Choose, false)?;
                assert!(a.typing());
                a
            }
            _ => on(10)?,
        };
        for k in every_key() {
            for bits in 0..8 {
                let m = mods(bits);
                let now = a.resolve(Chord::of(k, m));
                let told = format!("{} on {place}, now {:?}", Chord::of(k, m), now.map(id));
                let run = now.map(|i| &registry().list[i].run);
                let note = before::roll_key(k, m).filter(|_| place == "notes");
                let clips = before::grid_key(k, m).filter(|_| place == "launcher");
                let typing = place == "chooser";
                let curves = before::curve_key(k, m, typing).filter(|_| typing || place == "curve");
                let wave = before::wave_key(k, m).filter(|_| place == "audio");
                let row = place == "devices";
                let points = before::device_key(k, m, row).filter(|_| row || place == "device");
                let listing = place == "modules";
                let nodes = before::patch_key(k, m, listing).filter(|n| match place {
                    "canvas" | "modules" => true,
                    // Of all its keys, one was taken there as well.
                    _ => place == "patch rows" && *n == Nodes::List,
                });
                // Enter turned controls there with Ctrl as well, in small steps.
                let enter = matches!(k, K::RETURN | K::KP_ENTER) && bits & CTRL != 0;
                let own = [
                    "launcher.second",
                    "launcher.scene-second",
                    "launcher.next-block",
                    "launcher.previous-block",
                ];
                if let Some(note) = note {
                    assert!(matches!(run, Some(Run::Note(n)) if *n == note), "{told}");
                } else if let Some(want) = clips {
                    assert!(matches!(run, Some(Run::Grid(n)) if *n == want), "{told}");
                } else if curves == Some(Curves::Typed) {
                    // Text goes to the filter by itself, and no key takes it.
                    let new = [
                        "help.palette",
                        "help.shortcuts",
                        "help.explain",
                        "file.exchange",
                        "go.settings",
                        "transport.tap",
                        "keys.piano",
                        "keys.panel",
                        "keys.latch",
                        "keys.record",
                    ];
                    let known = |i| new.contains(&id(i)) || later(id(i));
                    assert!(now.is_none_or(known), "{told}");
                } else if let Some(want) = curves {
                    // Either way of the Enter key takes the marked parameter.
                    let want = match want {
                        Curves::Adjust(_) if typing => Curves::Adjust(1),
                        want => want,
                    };
                    assert!(matches!(run, Some(Run::Curve(n)) if *n == want), "{told}");
                } else if let Some(want) = wave {
                    assert!(matches!(run, Some(Run::Wave(n)) if *n == want), "{told}");
                } else if place == "canvas" && k == K::A && bits == SHIFT {
                    // Shift made no difference to that key. Now it automates.
                    assert_eq!(now.map(id), Some("patch.automate"));
                } else if let Some(want) = nodes {
                    assert!(matches!(run, Some(Run::Patch(n)) if *n == want), "{told}");
                } else if listing {
                    // Everything else was text for the list.
                    let new = [
                        "help.palette",
                        "help.shortcuts",
                        "modules.family-back",
                        "modules.family-next",
                    ];
                    let known = |i| new.contains(&id(i)) || helping(id(i));
                    assert!(now.is_none_or(known), "{told}");
                } else if let Some(want) = points {
                    assert!(matches!(run, Some(Run::Device(n)) if *n == want), "{told}");
                } else if place == "instrument" && enter {
                    let want = match bits & SHIFT {
                        0 => "instrument.raise-finely",
                        _ => "instrument.lower-finely",
                    };
                    assert_eq!(now.map(id), Some(want), "{told}");
                } else if place == "launcher" && now.is_some_and(|i| own.contains(&id(i))) {
                    // These fell through to the keys of every page, which took
                    // them as if neither Alt nor Ctrl were down.
                    assert!(bits & (ALT | CTRL) != 0, "{told}");
                } else if let Some(want) = before::special(k, m) {
                    assert_eq!(now.map(id), Some(want), "{told}");
                } else if let Some(want) = before::shortcut(k, m) {
                    assert!(matches!(run, Some(Run::Do(a)) if *a == want), "{told}");
                } else if let Some(i) = now {
                    // Keys that had no use before.
                    let new = [
                        "help.palette",
                        "help.shortcuts",
                        "help.explain",
                        "automation.help",
                        "device.add-band",
                        "go.ports",
                        "go.mappings",
                        "go.remotes",
                        "go.track-midi",
                        "transport.click",
                        "midi.panic",
                        "remote.take",
                        "control.learn",
                        "file.exchange",
                        "go.engine",
                        "go.modulators",
                        "go.settings",
                        "transport.tap",
                        "keys.piano",
                        "keys.panel",
                        "keys.latch",
                        "keys.record",
                        "audio.events",
                        "audio.sampler",
                        "audio.sampler-grid",
                        "audio.sampler-markers",
                        "notes.tools",
                        "touch.ring",
                    ];
                    let feel = [
                        "notes.lane-",
                        "notes.point-",
                        "notes.curve-",
                        "notes.pitch-",
                    ];
                    if feel.iter().any(|p| id(i).starts_with(p)) {
                        continue;
                    }
                    let row = registry().list[i].context == Context::Modulators;
                    assert!(row || new.contains(&id(i)) || later(id(i)), "{told}");
                    continue;
                } else {
                    continue;
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 1_300, "only {checked} keys compared");
    Ok(())
}

/// Where two sets of keys can be reached at once, none hides one of the other.
/// Esc alone goes from one mode to the next.
#[test]
fn keys_that_work_together_never_hide_each_other() -> Result<()> {
    let all_of = |a: &Studio, contexts: &[Context], place: &str| {
        let rows = registry().list.iter();
        for c in rows.filter(|c| contexts.contains(&c.context)) {
            for k in c.defaults.iter().filter(|k| k.key != K::ESCAPE) {
                assert_eq!(a.resolve(*k).map(id), Some(&*c.id), "{k} on {place}");
            }
        }
    };
    // The row of modulators below the pages it stands on.
    for (place, a) in [
        ("canvas", on(11)?),
        ("device", graph()?),
        ("instrument", playing(Kind::Polysynth)?),
    ] {
        assert!(a.layers().contains(&Context::Modulators), "{place}");
        all_of(&a, &[Context::Modulators], place);
    }
    all_of(&on(11)?, &[Context::Canvas], "canvas");
    // Step input while the page of note tools has the keys.
    let mut a = notes()?;
    a.midi.roll.tools.steps.on = true;
    (a.midi.roll.tools.open, a.midi.roll.tools.focus) = (true, true);
    assert_eq!(a.layers()[..2], [Context::NoteSteps, Context::NoteTools]);
    all_of(&a, &[Context::NoteSteps, Context::NoteTools], "note tools");
    Ok(())
}

#[test]
fn text_fields_keep_every_key_they_need() -> Result<()> {
    let mut a = fresh()?;
    // A letter given to a global action must not leak out of a field.
    a.desk
        .map
        .bind(index("transport.play"), chord("Y"), false, Clash::Ask)?;
    assert_eq!(a.resolve(chord("Y")).map(id), Some("transport.play"));
    a.track_name_open()?;
    assert!(a.typing());
    for k in every_key() {
        for bits in 0..8 {
            let c = Chord::of(k, mods(bits));
            let want = match k {
                K::ESCAPE => Some("text.cancel"),
                K::BACKSPACE => Some("text.erase"),
                // Adds a number to each value in a field that has several.
                K::RETURN | K::KP_ENTER if bits == CTRL => Some("text.add"),
                K::RETURN | K::KP_ENTER => Some("text.accept"),
                // The palette opens over a field too.
                K::K if bits == CTRL => Some("help.palette"),
                K::F8 if bits == CTRL => Some("help.shortcuts"),
                // So does the help.
                K::F1 if bits == SHIFT => Some("help.focus"),
                K::F8 if bits == SHIFT => Some("help.manual"),
                K::Q if bits == ALT | SHIFT => Some("help.keys"),
                K::F3 if bits == CTRL | SHIFT => Some("help.tour-back"),
                K::SPACE if bits == CTRL | ALT => Some("help.tour-next"),
                K::Q if bits == CTRL | SHIFT => Some("help.tour-leave"),
                _ => None,
            };
            assert_eq!(a.resolve(c).map(id), want, "{c} in a field");
        }
    }
    let name = a.now.session.tracks[0].lane.name.clone();
    for c in ["A", "Y", "Space", "Delete", "Tab"] {
        a.key(chord(c), false)?;
    }
    assert!(a.play.is_none() && a.typing());
    // Text goes to the palette while it is open, then to the field again.
    a.key(chord("Ctrl+K"), false)?;
    a.type_text("abc")?;
    assert_eq!(a.desk.palette.as_ref().unwrap().query, "abc");
    a.key(chord("Esc"), false)?;
    assert!(a.typing() && !a.overlay());
    a.type_text("Lead")?;
    a.key(chord("Enter"), true)?;
    assert!(a.typing(), "a held Enter does not accept");
    a.key(chord("Enter"), false)?;
    assert_ne!(name, "Lead");
    assert_eq!(a.now.session.tracks[0].lane.name, "Lead");

    // No action that works while typing may take a key that types.
    let palette = &registry().list[index("help.palette")];
    for bad in [
        "K",
        "Shift+K",
        "Space",
        "Enter",
        "Backspace",
        "Esc",
        "Up",
        "Ctrl+Backspace",
        "Keypad 1",
    ] {
        assert!(refuse(palette, chord(bad)).is_some(), "{bad}");
        let taken = a
            .desk
            .map
            .bind(index("help.palette"), chord(bad), false, Clash::Take);
        assert!(taken.is_err());
    }
    for good in ["F5", "Alt+K", "Ctrl+Shift+P"] {
        assert!(refuse(palette, chord(good)).is_none(), "{good}");
    }
    // Fixed keys cannot move, and Esc is never given away.
    for fixed in ["text.accept", "text.erase", "list.accept", "list.close"] {
        assert!(a
            .desk
            .map
            .bind(index(fixed), chord("F5"), false, Clash::Take)
            .is_err());
        assert!(a.desk.map.clear(index(fixed)).is_err());
    }
    let play = index("transport.play");
    assert!(a
        .desk
        .map
        .bind(play, chord("Esc"), false, Clash::Take)
        .is_err());
    assert!(a
        .desk
        .map
        .bind(
            play,
            Chord {
                key: K::LSHIFT,
                mods: SHIFT
            },
            false,
            Clash::Take
        )
        .is_err());
    // The piano roll may have its own Esc back.
    let clear = index("notes.clear");
    a.desk.map.clear(clear)?;
    assert_eq!(
        a.desk.map.bind(clear, chord("Esc"), false, Clash::Ask)?,
        Bound::Done
    );
    Ok(())
}

#[test]
fn registry_is_complete_and_free_of_clashes() {
    let reg = registry();
    let mut seen = std::collections::HashSet::new();
    for c in &reg.list {
        for k in &c.defaults {
            assert!(
                seen.insert((c.context, *k)),
                "{k} twice in {}",
                c.context.name()
            );
            assert_eq!(Chord::parse(&k.to_string()), Some(*k));
        }
        assert!(!c.name.is_empty() && !c.about.is_empty(), "{}", c.id);
        assert!(
            c.id.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-.".contains(c)),
            "{}",
            c.id
        );
        assert!(
            !c.about.ends_with('.') && c.about.chars().count() < 110,
            "{}",
            c.about
        );
        // Ids in the user's file and in links must lead back here.
        assert_eq!(reg.find(&c.id).map(id), Some(c.id.as_ref()));
        if c.defaults.is_empty() {
            assert!(!c.context.fixed(), "{}", c.id);
        }
    }
    let names = reg.categories();
    let unique: std::collections::HashSet<_> = names.iter().collect();
    assert_eq!(names.len(), unique.len(), "a category is split in two");
    // Aliases on tool pages lead to real actions.
    for c in controls::all() {
        if let Some(id) = c.alias() {
            assert!(reg.find(id).is_some(), "{id}");
        }
        assert!(c.named() || c.alias().is_none());
    }
    assert!(QUICK.iter().all(|id| reg.find(id).is_some()));
}

/// The row of modulators is under pages that have keys of their own. Whatever
/// it does stays in reach there, as no page takes one of its keys.
#[test]
fn no_page_takes_a_key_of_its_modulators() {
    let list = &registry().list;
    let of = |context: Context| list.iter().filter(move |c| c.context == context);
    for page in [
        Context::Mixer,
        Context::Device,
        Context::Devices,
        Context::Tree,
        Context::Canvas,
        Context::ZoneMap,
        Context::Sample,
        Context::Drawn,
        Context::Rows,
        Context::Sheet(Sheet::NoteFx),
        Context::Sheet(Sheet::Instrument),
        Context::Sheet(Sheet::Container),
        Context::Sheet(Sheet::Detail),
        Context::Sheet(Sheet::Midi),
        Context::Sheet(Sheet::Remotes),
        Context::Sheet(Sheet::TrackMidi),
        Context::Sheet(Sheet::Controllers),
        Context::Sheet(Sheet::Network),
        Context::Sheet(Sheet::Inserts),
        Context::Sheet(Sheet::Buses),
        Context::Sheet(Sheet::Sound),
        Context::Sheet(Sheet::Hosted),
        Context::Sheet(Sheet::Patch),
        Context::Sheet(Sheet::Modulators),
    ] {
        for (a, b) in of(page).flat_map(|a| of(Context::Modulators).map(move |b| (a, b))) {
            let mut keys = a.defaults.iter().filter(|k| b.defaults.contains(k));
            let same = keys.next();
            assert!(same.is_none(), "{:?} is {} and {}", same, a.id, b.id);
        }
    }
}
#[test]
fn chords_read_back_and_shorten() {
    for (text, key, mods) in [
        ("Ctrl++", K::PLUS, CTRL),
        ("Shift+Page Up", K::PAGEUP, SHIFT),
        ("Ctrl+Alt+Shift+F12", K::F12, ANY),
        ("Keypad +", K::KP_PLUS, 0),
        ("+", K::PLUS, 0),
        (",", K::COMMA, 0),
        ("Z", K::Z, 0),
    ] {
        let c = Chord { key, mods };
        assert_eq!(Chord::parse(text), Some(c));
        assert_eq!(c.to_string(), text);
    }
    assert_eq!(Chord::parse("shift+x"), None);
    for bad in ["", "Ctrl+", "Hello", "Ctrl+Nope", "Key x", "  "] {
        assert_eq!(Chord::parse(bad), None, "{bad:?}");
    }
    // Keys without a name still survive the file.
    for k in every_key() {
        let c = Chord { key: k, mods: CTRL };
        assert_eq!(Chord::parse(&c.to_string()), Some(c), "{c}");
    }
    let all = |s: &[&str]| brief(&s.iter().map(|s| chord(s)).collect::<Vec<_>>());
    assert_eq!(all(&["Ctrl+Left", "Ctrl+Right"]), "Ctrl+Left / Right");
    assert_eq!(all(&["Left", "Right", "Up", "Down"]), "Arrows");
    assert_eq!(
        all(&["Shift+Up", "Shift+Left", "Shift+Right", "Shift+Down"]),
        "Shift+Arrows"
    );
    assert_eq!(all(&["Tab", "Shift+Tab"]), "Tab, Shift+Tab");
    assert_eq!(all(&[]), "");
}

#[test]
fn fuzzy_search_ranks_what_was_meant_first() -> Result<()> {
    let s = |q, name| score(q, name, "", "", "");
    // Whole start, then word start, then middle, then loose letters.
    let order = ["Split clip", "Unsplit it", "Some plain list"].map(|n| s("split", n));
    assert!(order[0] > order[1] && order[1] > order[2], "{order:?}");
    assert!(s("sc", "Split clip") > s("sc", "Discard"));
    assert!(
        s("dupl clip", "Duplicate clip").is_some() && s("clip dupl", "Duplicate clip").is_some()
    );
    assert!(s("qntz", "Quantize starts").is_some());
    assert!(s("xyz", "Quantize starts").is_none() && s("split zebra", "Split clip").is_none());
    let mut a = notes()?;
    a.now.session.tracks[2].lane.name = "Warm Pad".into();
    let mut first = |query: &str| {
        a.desk.palette = None;
        a.toggle_palette().unwrap();
        a.type_text(query).unwrap();
        a.desk.palette.as_ref().unwrap().rows[0].name.clone()
    };
    for (query, want) in [
        ("undo", "Undo"),
        ("dup", "Duplicate clip"),
        ("quant", "Quantize starts"),
        ("mixer", "Go to Mixer"),
        ("add strip", "Add strip send"),
        ("warm", "Warm Pad"),
        ("track 3", "Warm Pad"),
        ("scene 7", "Scene 7"),
        ("ctrl+shift+s", "Save as"),
        ("sidechain key", "Sidechain: Key"),
        ("stop all", "Stop all launched clips"),
        ("overdub", "Overdub notes"),
        ("legato", "Slot legato on or off"),
        ("clock in", "Use it for: Clock input"),
        ("instrument pages", "Go to instrument pages"),
    ] {
        assert_eq!(first(query), want, "for {query}");
    }
    Ok(())
}

fn empty() -> Result<Studio> {
    let mut a = fresh()?;
    a.new_session()?;
    a.refresh_tools(740.);
    Ok(a)
}
/// Needs a sound card, a file dialog's worth of folders or a worker thread.
fn heavy(id: &str) -> bool {
    matches!(
        id,
        "transport.play"
            | "transport.record"
            | "file.save"
            | "file.save-copy"
            | "keys.record"
            | "file.export"
            | "file.browse"
            | "file.library"
            | "preset.next"
            | "preset.previous"
            | "file.export-dawproject"
            | "file.export-folder"
            | "file.export-midi"
            | "file.export-clips"
            | "file.export-parts"
            | "track.bounce"
            | "bounce.new-track"
            | "bounce.in-place"
            | "bounce.files"
            | "bounce.join"
            | "help.write-keys"
            | "audio.measure"
            | "launcher.launch"
            | "launcher.record"
            | "launcher.record-take"
            | "launcher.scene"
            | "launcher.second"
            | "launcher.scene-second"
            | "launcher.return"
            | "launcher.return-all"
            | "launcher.overdub"
            // Asks the device what it has.
            | "cue.outputs"
            // Need a MIDI port.
            | "sync.follow"
            | "launcher.set.clock"
            | "sync.send"
    )
}
/// Two linked automation clips in a lane, with the first one selected and copied.
fn clips_in_a_lane(performing: bool) -> Result<Studio> {
    use crate::studio::strands::{blocks::Deed, Key};
    let mut a = fresh()?;
    shell_tests::see(&mut a);
    a.strand_show(Owner::Track(0), Param::Volume)?;
    for d in [
        Deed::Make,
        Deed::Duplicate { linked: true },
        Deed::Step(-1),
        Deed::Copy,
    ] {
        a.strand_key(Key::Block(d))?;
    }
    assert!(a.blocks_ready());
    a.live.running = performing;
    Ok(a)
}
pub type State = (&'static str, fn() -> Result<Studio>);
/// The program in every situation that other commands work in.
pub fn states() -> [State; 34] {
    [
        ("devices", fresh),
        ("notes", notes),
        ("picked", || {
            let mut a = notes()?;
            a.roll_key(Note::All, false)?;
            a.roll_key(Note::Copy, false)?;
            Ok(a)
        }),
        ("empty", empty),
        ("edited", || {
            let mut a = fresh()?;
            a.cursor = 48_000;
            a.action(Split)?;
            a.action(Split).unwrap_err();
            a.action(Undo)?;
            a.action(Mute(0))?;
            Ok(a)
        }),
        ("performing", || {
            let mut a = notes()?;
            a.live.running = true;
            Ok(a)
        }),
        ("curve", || on(10)),
        ("a curve with points", || {
            let mut a = on(10)?;
            for at in [0, 24_000, 48_000] {
                a.cursor = at;
                a.curve_key(Curves::Insert, false)?;
                a.curve_key(Curves::Raise(1), false)?;
            }
            a.curve_key(Curves::All, false)?;
            a.curve_key(Curves::Copy, false)?;
            Ok(a)
        }),
        ("performing over a curve", || {
            let mut a = on(10)?;
            a.live.running = true;
            Ok(a)
        }),
        ("an audio clip", audio),
        ("a marked audio clip", || {
            let mut a = audio()?;
            a.wave_key(Audio::Extend(1), false)?;
            a.wave_key_up()?;
            a.wave_key(Audio::Add, false)?;
            a.wave_key_up()?;
            Ok(a)
        }),
        ("performing over an audio clip", || {
            let mut a = audio()?;
            a.live.running = true;
            Ok(a)
        }),
        ("launcher", || on(9)),
        ("an empty slot", || {
            let mut a = on(9)?;
            a.grid_key(Clips::Edge(true), false)?;
            assert!(a.now.session.tracks[0].lane.slot(a.live.slot).is_none());
            Ok(a)
        }),
        ("a scene", || {
            let mut a = on(9)?;
            a.grid_key(Clips::Copy, false)?;
            a.grid_key(Clips::Move(0, -1), false)?;
            assert!(a.live.head);
            Ok(a)
        }),
        ("instrument", || playing(Kind::Organ)),
        ("a container", || contained(session::rig::Kind::Selector)),
        ("devices in a container", || {
            let mut a = contained(session::rig::Kind::Layers)?;
            a.tree_enter()?;
            assert_eq!(a.layers()[0], Context::Tree);
            Ok(a)
        }),
        ("canvas", || on(11)),
        ("canvas with a patch", || {
            let mut a = on(11)?;
            a.patch_place(modular::Patch::preset(1))?;
            a.patch_key(Nodes::All, false)?;
            a.patch_key(Nodes::Copy, false)?;
            Ok(a)
        }),
        ("a setting on the canvas", || {
            let mut a = on(11)?;
            a.patch_place(modular::Patch::preset(1))?;
            for _ in 0..12 {
                a.patch_key(Nodes::Tab(1), false)?;
            }
            Ok(a)
        }),
        ("performing over the canvas", || {
            let mut a = on(11)?;
            a.patch_place(modular::Patch::preset(1))?;
            a.patch_key(Nodes::Tab(1), false)?;
            a.live.running = true;
            Ok(a)
        }),
        ("device", graph),
        ("performing over a device", || {
            let mut a = graph()?;
            a.live.running = true;
            Ok(a)
        }),
        ("a page with modulators", || {
            let mut a = graph()?;
            a.sway_add(crate::audio::modulation::Kind::Pad)?;
            a.sway_add(crate::audio::modulation::Kind::Lfo)?;
            Ok(a)
        }),
        ("assigning a modulator", || {
            let mut a = graph()?;
            a.sway_add(crate::audio::modulation::Kind::Pad)?;
            a.sway_key(Sway::Assign)?;
            a.sway_key(Sway::Target(1))?;
            a.sway_key(Sway::Amount(1, false))?;
            a.refresh_tools(740.);
            Ok(a)
        }),
        ("performing over modulators", || {
            let mut a = graph()?;
            a.sway_add(crate::audio::modulation::Kind::Lfo)?;
            a.live.running = true;
            Ok(a)
        }),
        ("a drum kit", || playing(Kind::Drums)),
        ("an automation lane", || {
            let mut a = fresh()?;
            shell_tests::see(&mut a);
            a.strand_show(Owner::Track(0), Param::Volume)?;
            Ok(a)
        }),
        ("an automation lane with marked time", || {
            let mut a = fresh()?;
            shell_tests::see(&mut a);
            a.strand_show(Owner::Track(0), Param::Pan)?;
            a.strand_show(Owner::Track(0), Param::Volume)?;
            for at in [0, 24_000, 48_000] {
                a.cursor = at;
                a.strand_key(Strand::Insert)?;
                a.strand_key(Strand::Raise(1))?;
            }
            a.strand_key(Strand::All)?;
            a.strand_key(Strand::Copy)?;
            a.strand_key(Strand::Mark)?;
            a.now
                .session
                .with_shelf(Owner::Track(0), |f| f.held.push(Param::Volume));
            Ok(a)
        }),
        ("an automation lane of clips", || clips_in_a_lane(false)),
        ("performing over a lane of clips", || clips_in_a_lane(true)),
        ("performing over an automation lane", || {
            let mut a = fresh()?;
            shell_tests::see(&mut a);
            a.strand_show(Owner::Track(0), Param::Volume)?;
            a.live.running = true;
            Ok(a)
        }),
        ("performing in the launcher", || {
            let mut a = on(9)?;
            a.live.running = true;
            Ok(a)
        }),
    ]
}
/// Whether the tests can run a command wherever they are.
pub fn harmless(c: &Command) -> bool {
    let known = matches!(
        c.run,
        Run::Do(_)
            | Run::Curve(_)
            | Run::Wave(_)
            | Run::Note(_)
            | Run::Call(_)
            | Run::Grid(_)
            | Run::Knob(..)
    );
    known && !heavy(&c.id)
}
#[test]
fn reasons_agree_with_what_the_actions_do() -> Result<()> {
    for (name, state) in states() {
        let (mut free, mut held) = (0, 0);
        for (i, c) in registry().list.iter().enumerate() {
            if !harmless(c) {
                continue;
            }
            let mut a = state()?;
            let layers = a.layers();
            let why = a.blocked_in(i, &layers);
            if !layers.contains(&c.context) {
                assert!(why.is_some(), "{} on {name}", c.id);
                continue;
            }
            let before = (
                a.now.id,
                a.now.track,
                a.now.clip,
                a.tab,
                a.midi.roll.count(),
            );
            let result = a.perform(i);
            let after = (
                a.now.id,
                a.now.track,
                a.now.clip,
                a.tab,
                a.midi.roll.count(),
            );
            match why {
                Some(why) => {
                    held += 1;
                    let quiet = result.is_err() || before == after;
                    assert!(quiet, "{} ran on {name} despite: {why}", c.id);
                }
                None => {
                    free += 1;
                    // Whether a sound has a pitch takes a while to find out, so
                    // this one only says so afterwards, and changes nothing.
                    let pitch = result.as_ref().is_err_and(|e| {
                        let why = e.to_string();
                        c.id == "audio.waves" && why.starts_with("No steady pitch was found")
                    });
                    assert!(
                        result.is_ok() || pitch && before == after,
                        "{} on {name}: {:#}",
                        c.id,
                        result.unwrap_err()
                    );
                }
            }
        }
        assert!(free > 15 && held > 0, "{name}: {free} free, {held} held");
    }
    Ok(())
}

/// Every control on show has a description. Used by the pages' own tests too.
pub fn documented(a: &Studio) {
    let Some(sheet) = a.sheet() else { return };
    for t in &a.panel.tools {
        if matches!(t.label.as_str(), "-" | "—") {
            continue;
        }
        let c = controls::find(sheet, t.group, &t.label);
        assert!(
            c.is_some(),
            "Add a row for \"{}\", \"{}\" to {sheet:?} in studio/controls.rs",
            t.group,
            t.label
        );
    }
}
/// Every page of controls in every state that changes what is on it. Used by
/// the test of the smallest window, too.
pub fn every_page(look: &mut dyn FnMut(&mut Studio)) -> Result<()> {
    use Sheet::*;
    for sheet in [
        Session,
        Engine,
        Master,
        Exchange,
        Project,
        Settings,
        Display,
        Touch,
        Takes,
        Recording,
        Clip,
        Stretch,
        Midi,
        Detail,
        NoteFx,
        Inserts,
        Buses,
        Sound,
        Time,
        Patch,
        Ports,
        Mappings,
        Remotes,
        TrackMidi,
        Controllers,
        Network,
        Wires,
        Cue,
        Outgoing,
        Bounce,
        Sync,
        SyncMidi,
    ] {
        let mut a = fresh()?;
        if sheet == Mappings {
            use crate::session::control::{Goal, Mapping, Signal, Source};
            let from = Source {
                port: String::new(),
                channel: None,
                signal: Signal::Cc(1),
            };
            let m = Mapping::new(from, Goal::Master);
            a.now.session.mappings.push(m);
        }
        if sheet == Controllers {
            // The one with the most settings of its own.
            a.station_add(":grid", None, true)?;
        }
        if sheet == Project {
            a.shelf.settings.recent = vec!["/x/Song.tcs".into()];
        }
        if sheet == Display {
            // With displays and windows for every list.
            display_page::tests::known(&mut a, true);
        }
        a.desk.height = 740.;
        a.open_sheet(sheet)?;
        assert_eq!(a.sheet(), Some(sheet));
        look(&mut a);
        for _ in 0..6 {
            if a.panel.tools[0].label != "Page" {
                break;
            }
            a.adjust(0, 1)?;
            a.refresh_tools(740.);
            if a.patch_ready() {
                // Past the last page of a patch lies its canvas.
                a.open_sheet(sheet)?;
            }
            look(&mut a);
        }
        if sheet == Stretch {
            // Slices have gaps to fill, other modes have formants.
            for _ in 0..4 {
                a.adjust(16, 1)?;
                a.refresh_tools(740.);
                look(&mut a);
            }
        }
        if sheet == Takes {
            // Tracks of audio and of notes have other sources.
            a.now.track = 1;
            a.refresh_tools(740.);
            look(&mut a);
        }
        if sheet == Wires {
            // With a device that has something for every list.
            wires::tests::every_face(&mut a, look)?;
        }
        if sheet == Outgoing {
            a.out_made(["/x/Mix.wav".into()]);
            a.refresh_tools(740.);
            look(&mut a);
        }
        if sheet == Exchange {
            a.exchange.last = Some(Default::default());
            a.exchange.results = true;
            a.refresh_tools(740.);
            look(&mut a);
        }
        if sheet == Bounce {
            let format = a.panel.tools.iter().position(|t| t.label == "Format");
            for _ in 0..6 {
                a.adjust(format.context("Format")?, 1)?;
                a.refresh_tools(740.);
                look(&mut a);
            }
        }
        if sheet == Master {
            // Lossy formats offer quality instead of bit depth.
            for _ in 0..6 {
                a.adjust(4, 1)?;
                a.refresh_tools(740.);
                look(&mut a);
            }
        }
        assert_eq!(a.sheet(), Some(sheet));
    }
    let mut a = empty()?;
    a.action(Tab(Page::Tools(3)))?;
    a.refresh_tools(740.);
    look(&mut a);
    for kind in Kind::ALL {
        let mut a = playing(kind)?;
        look(&mut a);
        for _ in 0..18 {
            a.adjust(0, 1)?;
            a.refresh_tools(740.);
            look(&mut a);
            for t in &a.panel.tools {
                assert!(
                    controls::plays(kind, t.group, &t.label),
                    "{kind:?} {}",
                    t.label
                );
            }
        }
        for n in 0..10 * usize::from(kind == Kind::Parts) {
            build(&mut a, n)?;
            look(&mut a);
            for _ in 0..6 {
                a.adjust(0, 1)?;
                a.refresh_tools(740.);
                look(&mut a);
            }
        }
        for engine in 1..KNOBS.len() * usize::from(kind == Kind::Drums) {
            // The knobs of a sound are on the page of the pads.
            for _ in 0..4 {
                if a.panel.tools[0].value.contains("Pads") {
                    break;
                }
                a.adjust(0, 1)?;
                a.refresh_tools(740.);
            }
            assert!(a.panel.tools[0].value.contains("Pads"));
            sound(&mut a, engine)?;
            look(&mut a);
        }
        for sheet in [Midi, Detail] {
            a.open_sheet(sheet)?;
            look(&mut a);
        }
    }
    // Containers of instruments, also without a layer and with those of pads.
    for kind in session::rig::Kind::ALL {
        let mut a = contained(kind)?;
        look(&mut a);
        if kind.room().contains(&0) {
            let rig = a.now.session.tracks[0].lane.rig.as_mut().unwrap();
            let cells = std::mem::take(&mut rig.cells);
            a.refresh_tools(740.);
            look(&mut a);
            let t = &mut a.now.session.tracks[0];
            t.lane.rig.as_mut().unwrap().cells = cells;
            t.add_cell(Default::default(), None, session::Lane::cell("B".into()))?;
            for c in &mut t.lane.rig.as_mut().unwrap().cells {
                c.pad = (kind == session::rig::Kind::Pads).then_some(0);
            }
            a.refresh_tools(740.);
            look(&mut a);
        }
    }
    // Note effects with long patterns have more pages of steps.
    let mut a = fresh()?;
    a.desk.height = 740.;
    a.open_sheet(NoteFx)?;
    a.midi_effects_for_test(session::notefx::Kind::ALL)?;
    a.refresh_tools(740.);
    for _ in session::notefx::Kind::ALL {
        a.adjust(1, 1)?;
        a.refresh_tools(740.);
        look(&mut a);
    }
    a.adjust(0, 1)?;
    a.refresh_tools(740.);
    for _ in 0..4 {
        a.adjust(20, 1)?;
        a.refresh_tools(740.);
        look(&mut a);
    }
    // And a generator has a page of its own there. A row plays keys of its own
    // or those that are held.
    a.midi_effects_for_test([session::notefx::Kind::Rows])?;
    for _ in 0..2 {
        a.refresh_tools(740.);
        look(&mut a);
        a.adjust(7, 1)?;
    }
    a.midi_effects_for_test([session::notefx::Kind::Strum])?;
    a.refresh_tools(740.);
    look(&mut a);
    // Every device has settings of its own, and buses have devices as well.
    for kind in Kinds::ALL {
        let mut a = graph()?;
        a.now.session.routing.add("Group")?;
        a.now.session.tracks[0].lane.sound.modules[0] = Module::new(kind);
        a.refresh_tools(740.);
        look(&mut a);
        let sets = picture::sets(&Module::new(kind)).map_or(0, |s| s.3);
        for _ in 0..sets {
            a.adjust(16, 1)?;
            a.refresh_tools(740.);
            look(&mut a);
        }
        a.adjust(3, 1)?;
        a.refresh_tools(740.);
        look(&mut a);
    }
    // Every kind of modulator, in every state that shows other settings.
    for kind in crate::audio::modulation::Kind::ALL {
        let mut a = fresh()?;
        a.sway_add(kind)?;
        a.open_modulators()?;
        a.refresh_tools(740.);
        assert_eq!(a.sheet(), Some(Modulators));
        look(&mut a);
    }
    // A route to a phase may go on around its ends.
    use crate::audio::{
        automation::{Owner, Param},
        modulation,
    };
    let mut a = fresh()?;
    a.sway_add(modulation::Kind::Lfo)?;
    a.sway_add(modulation::Kind::Macro)?;
    let owner = Owner::Track(a.now.track);
    let all = &a.now.session.tracks[a.now.track].lane.modulation.list;
    let mut specs = modulation::Kind::Lfo.specs().iter();
    let phase = specs.position(|s| s.name == "Phase");
    let to = Param::Modulator {
        modulator: all[all.len() - 2].id,
        kind: modulation::Kind::Lfo,
        param: phase.unwrap() as u8,
    };
    let from = all[all.len() - 1].id;
    modulation::assign(&mut a.now.session, owner, from, 0, &to, 0.2)?;
    a.open_modulators()?;
    a.refresh_tools(740.);
    look(&mut a);
    // One to the level of a track may only turn it down.
    let mut a = fresh()?;
    a.sway_add(modulation::Kind::Lfo)?;
    let owner = Owner::Track(a.now.track);
    let from = a.now.session.tracks[a.now.track].lane.modulation.list[0].id;
    modulation::assign(&mut a.now.session, owner, from, 0, &Param::Gain, 0.2)?;
    a.open_modulators()?;
    a.refresh_tools(740.);
    look(&mut a);
    // A device may ease towards what moves it.
    let mut a = graph()?;
    a.sway_add(modulation::Kind::Lfo)?;
    let owner = Owner::Track(0);
    let l = &a.now.session.tracks[0].lane;
    let m = &l.sound.modules[0];
    let to = Param::Module { module: m.id, kind: m.kind, param: 0 };
    let from = l.modulation.list[0].id;
    modulation::assign(&mut a.now.session, owner, from, 0, &to, 0.2)?;
    a.open_modulators()?;
    a.refresh_tools(740.);
    look(&mut a);
    let dir = tempfile::tempdir()?;
    for i in 0..12 {
        std::fs::create_dir(dir.path().join(format!("{i}")))?;
    }
    let mut a = fresh()?;
    a.browse(dir.path().into())?;
    a.refresh_tools(740.);
    look(&mut a);
    Ok(())
}
#[test]
fn every_control_is_described_and_every_description_is_used() -> Result<()> {
    with_room(describe_every_control)
}
fn describe_every_control() -> Result<()> {
    use Sheet::*;
    let mut seen = std::collections::HashSet::new();
    let mut look = |a: &mut Studio| {
        documented(a);
        let sheet = a.sheet().unwrap();
        for t in &a.panel.tools {
            if let Some(c) = controls::find(sheet, t.group, &t.label) {
                seen.insert(c.id());
            }
        }
    };
    every_page(&mut look)?;
    use device::Part::{Handle, Open, Power, Scroll};
    for part in [Handle(1), Open(0), Power(0), Scroll(1), Scroll(-1)] {
        let row = controls::row_of(Device(part));
        let id = row.and_then(|c| c.alias());
        assert!(registry().find(id.unwrap()).is_some(), "{part:?}");
    }
    use patch::Part::{Macro, Setting};
    for part in (0..patch::SETTINGS.len()).map(Setting).chain([Macro(2)]) {
        let row = controls::row_of(Action::Patch(part));
        let id = row.and_then(|c| c.alias());
        assert!(registry().find(id.unwrap()).is_some(), "{part:?}");
    }
    for c in controls::all() {
        // The first two draw their own controls, which are looked at there, and
        // so are the parts of a device's graph.
        // Those of plug-ins have tests that bring one along.
        let own = matches!(c.sheet, Automation | Audio | Hosted)
            || c.label == "Root key"
            || (c.sheet, c.group) == (Sound, "Graph")
            || (c.sheet, c.group) == (Patch, "Canvas");
        assert!(own || seen.contains(&c.id()), "{} is on no page", c.id());
    }
    Ok(())
}

#[test]
fn the_palette_leads_to_every_control() -> Result<()> {
    let n = palette_finds(notes()?)?;
    // An instrument container has a page of its own.
    assert!(palette_finds(contained(session::rig::Kind::Selector)?)? > n);
    Ok(())
}
fn palette_finds(mut a: Studio) -> Result<usize> {
    let mut found_all = 0;
    a.exchange.last = Some(Default::default());
    a.desk.height = 740.;
    let undo = a.undo.len();
    for (i, c) in registry().list.iter().enumerate() {
        let Run::Control(sheet, group, label, 1) = c.run else {
            continue;
        };
        // Quality shows with lossy formats and Root key with samplers.
        if matches!(label, "Quality" | "Root key") {
            continue;
        }
        // These come with an instrument, and have a test of their own.
        if a.missing(sheet, group, label).is_some() {
            continue;
        }
        if a.sheet() == Some(sheet) {
            a.action(Tab(Page::Devices))?;
        }
        a.toggle_palette()?;
        a.type_text(&c.name)?;
        let p = a.desk.palette.as_mut().unwrap();
        let found = p
            .rows
            .iter()
            .position(|e| e.name == c.name && e.category == c.category);
        p.at = found.unwrap_or_else(|| panic!("{} is not listed", c.id));
        a.key(chord("Enter"), false)
            .with_context(|| c.id.to_string())?;
        let k = a.panel.focus.unwrap();
        a.refresh_tools(740.);
        let t = &a.panel.tools[k];
        assert_eq!((t.group, t.label.as_str()), (group, label));
        assert_eq!(a.sheet(), Some(sheet));
        // Coming from another page only shows it.
        assert_eq!(a.undo.len(), undo, "{} changed the song", c.id);
        assert!(a.blocked_in(i, &a.layers()).is_none());
        found_all += 1;
    }
    Ok(found_all)
}

#[test]
fn palette_runs_jumps_and_remembers() -> Result<()> {
    let mut a = fresh()?;
    a.desk.height = 740.;
    let names = |a: &Studio| -> Vec<String> {
        let rows = &a.desk.palette.as_ref().unwrap().rows;
        rows.iter().map(|e| e.name.clone()).collect()
    };
    let run = |a: &mut Studio, query: &str, key: &str| {
        a.key(chord("Ctrl+Enter"), false)?;
        a.type_text(query)?;
        a.key(chord(key), false)
    };
    a.key(chord("Ctrl+K"), false)?;
    assert!(a.overlay() && a.typing());
    // The second press closes it, as does Esc.
    a.key(chord("Ctrl+K"), false)?;
    assert!(!a.overlay());

    // An action that cannot run says why and stays in the list.
    assert!(run(&mut a, "undo", "Enter").is_err());
    let p = a.desk.palette.as_ref().unwrap();
    assert_eq!(
        (p.rows[0].name.as_str(), p.rows[0].why),
        ("Undo", Some("Nothing to undo"))
    );
    a.key(chord("Esc"), false)?;

    let bpm = a.now.session.bpm;
    run(&mut a, "mute track", "Enter")?;
    assert!(a.now.session.tracks[0].lane.mute && !a.overlay());
    run(&mut a, "undo", "Enter")?;
    assert!(!a.now.session.tracks[0].lane.mute);
    // Recent choices come first when nothing is typed.
    a.key(chord("Ctrl+K"), false)?;
    assert_eq!(names(&a)[..2], ["Undo".to_string(), "Mute track".into()]);
    a.key(chord("Esc"), false)?;

    // A control on the page in view is used at once, in both directions.
    a.action(Tab(Page::Tools(1)))?;
    a.refresh_tools(740.);
    run(&mut a, "inputs tempo", "Enter")?;
    assert_eq!(a.now.session.bpm.f64(), bpm.f64() + 1.);
    a.refresh_tools(740.);
    run(&mut a, "inputs tempo", "Shift+Enter")?;
    assert_eq!(a.now.session.bpm, bpm);

    // Tracks, markers and scenes by name.
    run(&mut a, "bell echo", "Enter")?;
    assert_eq!(a.now.track, 5);
    a.cursor = a.now.session.section(0).frame + 4 * 96_000;
    let at = a.cursor;
    a.now.session.timing(session::Marker {
        frame: at,
        bpm: 140.into(),
        meter: 3,
    })?;
    a.cursor = 0;
    run(&mut a, "marker 2", "Enter")?;
    assert_eq!(a.cursor, at);
    run(&mut a, "section 1", "Enter")?;
    assert_eq!(a.cursor, 0);
    run(&mut a, "scene 12", "Enter")?;
    assert_eq!((a.live.slot, a.tab), (11, Page::Tools(9)));
    assert!(!a.live.running, "showing a scene does not launch it");
    run(&mut a, "go to patch", "Enter")?;
    assert_eq!(a.tab, Page::Tools(11));
    Ok(())
}

#[test]
fn palette_moves_by_keys_wheel_and_pointer() -> Result<()> {
    let mut a = fresh()?;
    a.desk.height = 740.;
    a.toggle_palette()?;
    let shown = crate::workspace::palette::palette_rows(740.);
    let spot = |a: &Studio| {
        let p = a.desk.palette.as_ref().unwrap();
        (p.at, p.top, p.rows.len())
    };
    let count = spot(&a).2;
    assert!(count > shown * 2);
    for (key, at) in [
        ("Down", 1),
        ("Up", 0),
        ("Up", count - 1),
        ("Down", 0),
        ("Page Down", shown),
        ("Page Up", 0),
        ("End", count - 1),
        ("Home", 0),
    ] {
        a.key(chord(key), true).ok();
        a.key(chord(key), false).ok();
        // Arrows and pages repeat while held, so step back once.
        if matches!(key, "Down" | "Up") {
            let back = if key == "Down" { "Up" } else { "Down" };
            a.key(chord(back), false)?;
        } else if key == "Page Down" {
            a.key(chord("Page Up"), false)?;
        }
        let (now, top, _) = spot(&a);
        assert_eq!(now, at, "after {key}");
        assert!((top..top + shown).contains(&now));
    }
    a.overlay_wheel(-1.);
    assert_eq!((spot(&a).0, spot(&a).1), (3, 3));
    a.overlay_wheel(-1e6);
    assert_eq!(spot(&a).1, count - shown);
    a.overlay_wheel(1e6);
    assert_eq!((spot(&a).0, spot(&a).1), (shown - 1, 0));
    // Clicks on a row run it, and a click outside closes.
    a.type_text("go to mixer")?;
    a.overlay_press(Spot::Row(0), 1)?;
    assert!(a.tab == Page::Mixer && !a.overlay());
    a.action(Action::Command(index("help.palette") as u16))?;
    a.overlay_press(Spot::Panel, 1)?;
    assert!(a.overlay());
    a.overlay_press(Spot::Backdrop, 1)?;
    assert!(!a.overlay());
    // Typing nothing useful is safe. The mixer has keys and actions of its own.
    a.action(Tab(Page::Devices))?;
    a.toggle_palette()?;
    let count = spot(&a).2;
    a.type_text("zzzzqqq")?;
    assert_eq!(spot(&a).2, 0);
    for k in ["Down", "Page Down", "End", "Enter", "Shift+Enter"] {
        a.key(chord(k), false)?;
    }
    a.overlay_wheel(-3.);
    a.key(chord("Backspace"), false)?;
    a.key(chord("Ctrl+Backspace"), false)?;
    assert_eq!(spot(&a).2, count);
    Ok(())
}

#[test]
fn palette_and_page_keys_work_while_recording_and_performing() -> Result<()> {
    let mut a = notes()?;
    a.live.running = true;
    a.key(chord("Ctrl+K"), false)?;
    a.type_text("split")?;
    let p = a.desk.palette.as_ref().unwrap();
    let split = p.rows.iter().find(|e| e.name == "Split clip").unwrap();
    assert_eq!(split.why, Some("Stop the performance first"));
    a.key(chord("Esc"), false)?;
    // F8 is a list of actions, so each decides for itself.
    a.action(Tab(Page::Tools(7)))?;
    a.refresh_tools(740.);
    let k = QUICK.iter().position(|id| *id == "help.shortcuts").unwrap();
    a.adjust(k, 1)?;
    assert!(a.desk.editor.is_some());
    a.key(chord("Esc"), false)?;
    let k = QUICK.iter().position(|id| *id == "edit.split").unwrap();
    assert!(a.adjust(k, 1).is_err());
    Ok(())
}

// ----------------------------------------------------------------- keymap

#[test]
fn rebinding_swaps_takes_adds_clears_and_resets() -> Result<()> {
    let mut m = Keymap::default();
    let [play, split, dup, snap] = [
        "transport.play",
        "edit.split",
        "edit.duplicate",
        "edit.snap",
    ]
    .map(index);
    let find = |m: &Keymap, k: &str| m.find(&[Context::Global], chord(k)).map(id);
    // A free key, then a clash that asks and changes nothing.
    assert_eq!(
        m.bind(play, chord("Ctrl+P"), false, Clash::Ask)?,
        Bound::Done
    );
    assert_eq!(find(&m, "Ctrl+P"), Some("transport.play"));
    assert_eq!(find(&m, "Space"), None);
    assert_eq!(
        m.bind(split, chord("Ctrl+D"), false, Clash::Ask)?,
        Bound::Taken(dup)
    );
    assert_eq!(
        (find(&m, "S"), find(&m, "Ctrl+D")),
        (Some("edit.split"), Some("edit.duplicate"))
    );
    m.bind(split, chord("Ctrl+D"), false, Clash::Swap)?;
    assert_eq!(
        (find(&m, "S"), find(&m, "Ctrl+D")),
        (Some("edit.duplicate"), Some("edit.split"))
    );
    m.bind(snap, chord("S"), false, Clash::Take)?;
    assert_eq!((find(&m, "S"), m.keys(dup)), (Some("edit.snap"), &[][..]));
    // The defaults of one action, while another holds its key.
    assert_eq!(m.reset(split, Clash::Ask)?, Bound::Taken(snap));
    assert_eq!(m.reset(split, Clash::Take)?, Bound::Done);
    assert_eq!((find(&m, "S"), m.keys(snap)), (Some("edit.split"), &[][..]));
    assert!(!m.changed(split) && m.changed(snap) && m.changes() == 3);
    m.bind(play, chord("F13"), true, Clash::Ask)?;
    assert_eq!(m.keys(play), [chord("Ctrl+P"), chord("F13")]);
    m.clear(play)?;
    assert!(m.keys(play).is_empty() && m.label("transport.play").is_empty());
    m.reset_all()?;
    assert_eq!(m.changes(), 0);
    for (i, c) in registry().list.iter().enumerate() {
        assert_eq!(m.keys(i), c.defaults, "{}", c.id);
    }
    // The same key in another place is no clash. The page on show wins.
    let zoom = index("notes.fit");
    assert_eq!(
        m.bind(zoom, chord("Ctrl+S"), false, Clash::Ask)?,
        Bound::Done
    );
    let layers = [Context::Notes, Context::Global];
    assert_eq!(m.find(&layers, chord("Ctrl+S")), Some(zoom));
    assert_eq!(find(&m, "Ctrl+S"), Some("file.save"));
    // Only defaults ignore other modifiers. Exact keys always win over them.
    assert_eq!(find(&m, "Shift+Space"), Some("transport.play"));
    m.bind(snap, chord("Shift+Space"), false, Clash::Ask)?;
    assert_eq!(find(&m, "Shift+Space"), Some("edit.snap"));
    assert_eq!(find(&m, "Ctrl+Shift+Space"), None);
    for n in 0..MOST - 1 {
        m.bind(snap, chord(&format!("F{}", 13 + n)), true, Clash::Ask)?;
    }
    assert!(m.bind(snap, chord("F24"), true, Clash::Ask).is_err());
    Ok(())
}

#[test]
fn shortcuts_are_kept_in_a_file_that_forgives() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("not/yet/there/keys.json");
    let [play, split, dup] = ["transport.play", "edit.split", "edit.duplicate"].map(index);
    let (mut m, note) = Keymap::load(path.clone());
    assert!(note.is_none() && !path.exists(), "reading writes nothing");
    m.bind(play, chord("Ctrl+P"), false, Clash::Ask)?;
    m.clear(split)?;
    let list = |p: &Path| -> Vec<String> {
        let names = std::fs::read_dir(p.parent().unwrap()).unwrap().flatten();
        names
            .map(|e| e.file_name().into_string().unwrap())
            .collect()
    };
    assert_eq!(list(&path), ["keys.json"], "no temporary file stays behind");
    let (back, note) = Keymap::load(path.clone());
    assert!(note.is_none());
    assert_eq!(back.keys(play), [chord("Ctrl+P")]);
    assert!(back.keys(split).is_empty());
    let text = std::fs::read_to_string(&path)?;
    assert!(text.contains("\"version\": 1") && !text.contains("edit.undo"));

    // Two windows: the later save keeps what the other one stored.
    let (mut other, _) = Keymap::load(path.clone());
    m.bind(dup, chord("F13"), false, Clash::Ask)?;
    other.bind(index("edit.snap"), chord("F14"), false, Clash::Ask)?;
    let (back, _) = Keymap::load(path.clone());
    assert_eq!(back.keys(dup), [chord("F13")]);
    assert_eq!(back.keys(index("edit.snap")), [chord("F14")]);

    // Actions from another version stay, unreadable keys and clashes go.
    let odd = r#"{"version": 1, "extra": true, "keys": {
        "future.action": ["Ctrl+J"], "transport.play": ["Ctrl+Bogus"],
        "edit.split": ["R", 7], "edit.duplicate": "Ctrl+D",
        "text.accept": ["F5"], "help.palette": ["K"]}}"#;
    std::fs::write(&path, odd)?;
    let (mut m, note) = Keymap::load(path.clone());
    assert!(note.unwrap().contains("Skipped 5"));
    assert_eq!(
        m.keys(play),
        [chord("Space")],
        "damage falls back to the default"
    );
    // The user's R wins over the default of Record.
    assert_eq!(m.keys(split), [chord("R")]);
    assert!(m.keys(index("transport.record")).is_empty());
    assert_eq!(m.label("text.accept"), "Enter");
    m.bind(dup, chord("F13"), false, Clash::Ask)?;
    let text = std::fs::read_to_string(&path)?;
    assert!(text.contains("future.action") && text.contains("Ctrl+J"));
    assert_eq!(
        std::fs::read_to_string(path.with_extension("json.bak"))?,
        odd
    );

    // Garbage of every kind gives the defaults, and is kept on the first save.
    for bad in [
        "",
        "{",
        "[]",
        "null",
        r#"{"keys": 3}"#,
        "\u{0}\u{1}",
        r#"{"version":9}"#,
    ] {
        std::fs::write(&path, bad)?;
        let (mut m, note) = Keymap::load(path.clone());
        assert!(note.is_some() && m.changes() == 0, "{bad:?}");
        m.bind(play, chord("F13"), false, Clash::Ask)?;
        assert_eq!(
            std::fs::read_to_string(path.with_extension("json.bak"))?,
            bad
        );
        assert_eq!(Keymap::load(path.clone()).0.keys(play), [chord("F13")]);
    }
    // A newer file is read as far as it is understood, and kept.
    let newer = r#"{"version": 2, "keys": {"transport.play": ["F15"]}}"#;
    std::fs::write(&path, newer)?;
    let (mut m, _) = Keymap::load(path.clone());
    assert_eq!(m.keys(play), [chord("F15")]);
    m.clear(split)?;
    assert_eq!(
        std::fs::read_to_string(path.with_extension("json.bak"))?,
        newer
    );

    // A save that fails says so, leaves the file alone and works until closing.
    let before = std::fs::read_to_string(&path)?;
    let blocked = dir.path().join("file/keys.json");
    std::fs::write(dir.path().join("file"), "x")?;
    let (mut m, _) = Keymap::load(blocked.clone());
    let e = m.bind(play, chord("F16"), false, Clash::Ask).unwrap_err();
    assert!(format!("{e:#}").contains("until you close"));
    assert_eq!(m.keys(play), [chord("F16")]);
    // The next change does not forget it, and both are stored once they can be.
    assert!(m.clear(split).is_err());
    std::fs::remove_file(dir.path().join("file"))?;
    m.bind(dup, chord("F17"), false, Clash::Ask)?;
    let (back, _) = Keymap::load(blocked);
    assert_eq!(back.keys(play), [chord("F16")]);
    assert!(back.keys(split).is_empty() && back.keys(dup) == [chord("F17")]);
    assert_eq!(std::fs::read_to_string(&path)?, before);
    Ok(())
}

#[test]
fn shortcut_file_follows_the_users_settings_folder() {
    let p = |s: &str| Some(PathBuf::from(s));
    let place = |c, h| Keymap::place(c, h).map(|p| p.display().to_string());
    let want = |s: &str| Some(s.to_string());
    assert_eq!(
        place(p("/path/to/cfg"), p("/path/to/home")),
        want("/path/to/cfg/trackcraft/keys.json")
    );
    assert_eq!(
        place(None, p("/path/to/home")),
        want("/path/to/home/.config/trackcraft/keys.json")
    );
    // The standard says to ignore a relative folder.
    assert_eq!(
        place(p("cfg"), p("/path/to/home")),
        want("/path/to/home/.config/trackcraft/keys.json")
    );
    assert_eq!(place(None, None), None);
}

#[test]
fn a_new_session_keeps_the_shortcuts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = fresh()?;
    a.load_keys(Some(dir.path().join("keys.json")));
    a.desk
        .map
        .bind(index("file.new"), chord("F13"), false, Clash::Ask)?;
    a.key(chord("F13"), false)?;
    assert!(a.now.session.tracks.is_empty());
    assert_eq!(a.desk.map.label("file.new"), "F13");
    // Pages show the key now in use.
    a.refresh_tools(740.);
    assert_eq!(a.panel.tools[0].value, "F13");
    a.action(Tab(Page::Tools(7)))?;
    a.refresh_tools(740.);
    let new = a.panel.tools.iter().find(|t| t.label == "New session");
    assert_eq!(new.unwrap().value, "F13");
    Ok(())
}

#[test]
fn a_control_can_have_a_key_on_its_page() -> Result<()> {
    let mut a = on(1)?;
    a.cursor = 9_600;
    let punch = index("takes.punch.in-at-cursor");
    a.desk.map.bind(punch, chord("I"), false, Clash::Ask)?;
    a.key(chord("I"), false)?;
    assert_eq!(a.panel.punch_in, Some(9_600));
    let slower = index("takes.inputs.tempo.lower");
    a.desk.map.bind(slower, chord(","), false, Clash::Ask)?;
    let bpm = a.now.session.bpm;
    a.key(chord(","), false)?;
    assert_eq!(a.now.session.bpm.f64(), bpm.f64() - 1.);
    // Elsewhere the same key does nothing.
    a.action(Tab(Page::Devices))?;
    a.key(chord(","), false)?;
    assert_eq!(a.now.session.bpm.f64(), bpm.f64() - 1.);
    Ok(())
}

// --------------------------------------------------------- shortcuts page

fn editing() -> Result<Studio> {
    let mut a = fresh()?;
    a.desk.height = 740.;
    a.key(chord("Ctrl+F8"), false)?;
    Ok(a)
}
fn page(a: &Studio) -> &palette::Editor {
    a.desk.editor.as_ref().unwrap()
}
#[test]
fn shortcuts_page_changes_a_key_from_the_keyboard() -> Result<()> {
    let mut a = editing()?;
    a.type_text("split clip")?;
    assert_eq!(page(&a).selected().map(id), Some("edit.split"));
    a.key(chord("Enter"), false)?;
    assert!(matches!(page(&a).mode, Mode::Capture { add: false, .. }) && !a.typing());
    // Modifiers alone wait, and a held Enter is not taken for the answer.
    a.key(
        Chord {
            key: K::LCTRL,
            mods: CTRL,
        },
        false,
    )?;
    a.key(chord("Enter"), true)?;
    assert!(matches!(page(&a).mode, Mode::Capture { .. }));
    a.key(chord("Ctrl+D"), false)?;
    assert!(matches!(page(&a).mode, Mode::Ask { .. }));
    assert_eq!(
        page(&a).choices(&a.desk.map),
        ["Swap keys", "Use it here", "Cancel"]
    );
    // Cancel from the prompt.
    a.key(chord("Esc"), false)?;
    assert_eq!(a.desk.map.label("edit.split"), "S");
    a.key(chord("Enter"), false)?;
    a.key(chord("Ctrl+D"), false)?;
    a.key(chord("Enter"), false)?;
    assert_eq!(a.desk.map.label("edit.split"), "Ctrl+D");
    assert_eq!(a.desk.map.label("edit.duplicate"), "S");
    // Capture takes keys the page uses, and only Esc cancels it.
    a.key(chord("Shift+Enter"), false)?;
    assert!(matches!(page(&a).mode, Mode::Capture { add: true, .. }));
    a.key(chord("Esc"), false)?;
    assert_eq!(a.desk.map.keys(index("edit.split")).len(), 1);
    a.key(chord("Shift+Enter"), false)?;
    a.key(chord("Alt+Delete"), false)?;
    assert_eq!(a.desk.map.keys(index("edit.split")).len(), 2);
    a.key(chord("Delete"), false)?;
    assert!(a.desk.map.keys(index("edit.split")).is_empty());
    a.key(chord("Ctrl+Delete"), false)?;
    // Its default key now belongs to Duplicate.
    assert!(matches!(page(&a).mode, Mode::Ask { chord: None, .. }));
    a.key(chord("Enter"), false)?;
    assert_eq!(a.desk.map.label("edit.split"), "S");
    assert!(a.desk.map.label("edit.duplicate").is_empty());
    // Reset all asks first, and the safe answer is chosen.
    for (key, left) in [(None, 1), (Some("Left"), 0)] {
        while page(&a).focus != 6 {
            a.key(chord("Tab"), false)?;
        }
        a.key(chord("Enter"), false)?;
        if let Some(key) = key {
            a.key(chord(key), false)?;
        }
        a.key(chord("Enter"), false)?;
        assert_eq!(a.desk.map.changes(), left);
    }
    // Refusals are told in words.
    a.key(chord("Ctrl+Backspace"), false)?;
    a.type_text("command palette")?;
    a.key(chord("Enter"), false)?;
    a.key(chord("P"), false)?;
    assert!(
        page(&a).note.contains("while you type"),
        "{}",
        page(&a).note
    );
    a.key(chord("Ctrl+Backspace"), false)?;
    a.type_text("accept text")?;
    a.key(chord("Enter"), false)?;
    assert!(page(&a).note.contains("fixed"));
    a.key(chord("Esc"), false)?;
    assert!(!a.overlay());
    Ok(())
}
#[test]
fn shortcuts_page_browses_finds_by_key_and_takes_the_pointer() -> Result<()> {
    let mut a = editing()?;
    let all = page(&a).rows.len();
    assert_eq!(all, registry().list.len());
    let names = registry().categories();
    for name in &names {
        a.key(chord("Right"), false)?;
        let rows = &page(&a).rows;
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|i| registry().list[*i].category == *name));
    }
    a.key(chord("Right"), false)?;
    assert_eq!(page(&a).rows.len(), all);
    // Ctrl+D runs different things in the arrangement, notes and clips.
    a.key(chord("Ctrl+F"), false)?;
    a.key(chord("Ctrl+D"), false)?;
    let found: Vec<_> = page(&a).rows.iter().map(|i| id(*i)).collect();
    let want = [
        "edit.duplicate",
        "lanes.duplicate",
        "blocks.duplicate",
        "notes.duplicate",
        "launcher.duplicate",
        "tree.duplicate",
        "patch.duplicate",
    ];
    assert_eq!(found, want);
    a.key(chord("Ctrl+F"), false)?;
    a.key(chord("Ctrl+Alt+F19"), false)?;
    assert!(page(&a).rows.is_empty());
    a.key(chord("Enter"), false)?;
    a.key(chord("Backspace"), false)?;
    assert_eq!(page(&a).rows.len(), all);
    // Typing a key's name works too.
    a.type_text("ctrl+shift+b")?;
    assert_eq!(page(&a).selected().map(id), Some("track.bounce"));
    a.key(chord("Ctrl+Backspace"), false)?;

    let at = names.iter().position(|n| *n == "Edit").unwrap();
    a.overlay_press(Spot::Category(at as u16 + 1), 1)?;
    a.overlay_press(Spot::Row(2), 1)?;
    assert_eq!(page(&a).selected().map(id), Some("edit.split"));
    // A second click on the row, or the button, changes it.
    a.overlay_press(Spot::Row(2), 1)?;
    assert!(matches!(page(&a).mode, Mode::Capture { .. }));
    // Clicking away cancels without closing.
    a.overlay_press(Spot::Backdrop, 1)?;
    assert!(page(&a).mode == Mode::Browse);
    a.overlay_press(Spot::Button(0), 1)?;
    a.key(chord("G"), false)?;
    a.overlay_press(Spot::Choice(1), 1)?;
    assert_eq!(a.desk.map.label("edit.split"), "G");
    assert!(a.desk.map.label("edit.snap").is_empty());
    // Tab reaches every button and comes back to the list.
    a.overlay_press(Spot::Field, 1)?;
    for i in 1..=BUTTONS.len() + 1 {
        a.key(chord("Tab"), false)?;
        assert_eq!(page(&a).focus, i % (BUTTONS.len() + 1));
    }
    a.key(chord("Shift+Tab"), false)?;
    assert_eq!(page(&a).focus, BUTTONS.len());
    a.overlay_wheel(-2.);
    a.overlay_press(Spot::Button(BUTTONS.len() as u8 - 1), 1)?;
    assert!(!a.overlay());
    Ok(())
}

/// However many categories there are, each has a row of its own, and those
/// that do not fit are reached by the arrows and by the wheel.
#[test]
fn categories_of_the_shortcuts_page_never_lie_on_each_other() -> Result<()> {
    use crate::studio::shell_tests::look;
    let count = registry().categories().len() + 1;
    for size in [(1440, 900), (1160, 740), (900, 560)] {
        let mut a = editing()?;
        let drawn = |a: &mut Studio| -> Vec<(u16, Hit)> {
            look(a, size);
            let hits = a.hits.iter().filter_map(|h| match h.action {
                Action::Overlay(Spot::Category(i)) => Some((i, *h)),
                _ => None,
            });
            hits.collect()
        };
        let check = |rows: &[(u16, Hit)]| {
            for pair in rows.windows(2) {
                let (one, two) = (&pair[0].1, &pair[1].1);
                assert!(one.y + one.h <= two.y, "{one:?} is on {two:?} at {size:?}");
                assert_eq!(pair[0].0 + 1, pair[1].0);
            }
            assert!(rows.iter().all(|r| r.1.h >= 20.), "{size:?}");
            assert!(rows.len() > 5, "{size:?}");
        };
        let rows = drawn(&mut a);
        check(&rows);
        // The buttons below stay free.
        let close = a
            .hits
            .iter()
            .find(|h| h.action == Action::Overlay(Spot::Button(0)));
        let last = rows.last().unwrap().1;
        assert!(last.y + last.h <= close.unwrap().y, "{size:?}");
        assert!(rows.len() < count, "this window has room for all of them");
        // The arrows bring the chosen one into view, both ways around.
        for step in ["Right", "Left"] {
            for _ in 0..count {
                a.key(chord(step), false)?;
                let at = page(&a).category as u16;
                let rows = drawn(&mut a);
                check(&rows);
                assert!(rows.iter().any(|r| r.0 == at), "{at} at {size:?}");
            }
            assert_eq!(page(&a).category, 0);
        }
        // The wheel moves the column under the pointer and nothing else.
        let (at, top) = (page(&a).at, page(&a).top);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..count {
            let rows = drawn(&mut a);
            check(&rows);
            seen.extend(rows.iter().map(|r| r.0));
            // Between two rows as well.
            let (x, y) = (rows[1].1.x + 9., rows[1].1.y + rows[1].1.h + 0.5);
            a.motion(x, y);
            a.overlay_wheel(-1.);
        }
        assert_eq!(seen.len(), count, "{size:?}");
        assert_eq!((page(&a).at, page(&a).top), (at, top));
        // A click takes the row that is there.
        let rows = drawn(&mut a);
        let (want, h) = rows.last().copied().unwrap();
        assert_eq!(want as usize, count - 1);
        a.motion(h.x + 9., h.y + 9.);
        a.press(h.x + 9., h.y + 9.)?;
        a.release()?;
        assert_eq!(page(&a).category, want as usize);
        // Elsewhere the wheel moves the actions, as it did.
        a.key(chord("Right"), false)?;
        drawn(&mut a);
        a.hover = None;
        a.overlay_wheel(-2.);
        assert!(page(&a).top > 0 && page(&a).shelf == 0);
    }
    Ok(())
}

#[test]
fn key_list_is_written_from_the_registry() -> Result<()> {
    let mut m = Keymap::default();
    m.bind(index("transport.play"), chord("Ctrl+P"), false, Clash::Ask)?;
    m.bind(index("edit.snap"), chord("|"), false, Clash::Ask)?;
    let text = m.markdown();
    assert!(text.contains("| Play or pause | Ctrl+P | Everywhere |"));
    assert!(text.contains("\\|"), "a bar in a table cell is escaped");
    for c in &registry().list {
        let name = c.name.replace('|', "\\|");
        assert!(text.contains(&format!("| {name} |")), "{}", c.id);
    }
    // Every row of a table has the same number of cells.
    for line in text.lines().filter(|l| l.starts_with('|')) {
        assert_eq!(line.replace("\\|", "").matches('|').count(), 5, "{line}");
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("keys.md");
    m.write_list(&path)?;
    assert_eq!(std::fs::read_to_string(&path)?, text);
    assert!(m.write_list(&path).is_err(), "an existing file is kept");
    Ok(())
}

#[test]
fn hints_name_the_control_and_its_key() -> Result<()> {
    let mut a = on(1)?;
    let find = |a: &Studio, label: &str| {
        let at = a.panel.tools.iter().position(|t| t.label == label);
        explain(&a.view(), Action::Tool(at.unwrap())).unwrap()
    };
    let h = find(&a, "In at cursor");
    assert_eq!(h.about, "Keep recorded audio from the playhead on");
    assert!(h.extra.is_empty() && h.keys.is_empty());
    let h = find(&a, "Tempo");
    assert_eq!(h.extra, ["Right-click lowers it"]);
    // A control that stands for an action shares its description and key.
    let h = find(&a, "Record / stop");
    assert_eq!((h.keys.as_str(), h.about.is_empty()), ("R", false));
    a.desk
        .map
        .bind(index("transport.record"), chord("F13"), false, Clash::Ask)?;
    assert_eq!(find(&a, "Record / stop").keys, "F13");
    assert_eq!(explain(&a.view(), Action::Record).unwrap().keys, "F13");
    a.action(Tab(Page::Tools(7)))?;
    a.refresh_tools(740.);
    for (i, id) in QUICK.iter().enumerate() {
        let h = explain(&a.view(), Action::Tool(i)).unwrap();
        assert_eq!(h.title, registry().list[index(id)].name);
    }
    a.key(chord("Ctrl+F1"), false)?;
    assert!(a.desk.explain);
    Ok(())
}

/// Choose a palette row by the name and category of its action, and use it.
fn choose(a: &mut Studio, i: usize, key: &str) -> Result<()> {
    let c = &registry().list[i];
    a.toggle_palette()?;
    a.type_text(&c.name)?;
    let p = a.desk.palette.as_mut().unwrap();
    let mine = |e: &palette::Entry| e.name == c.name && e.category == c.category;
    let found = p.rows.iter().position(mine);
    p.at = found.unwrap_or_else(|| panic!("{} is not listed", c.id));
    a.key(chord(key), false).with_context(|| c.id.to_string())
}

#[test]
fn the_palette_leads_to_every_control_of_every_instrument() -> Result<()> {
    let mut left: std::collections::HashSet<_> = registry()
        .list
        .iter()
        .filter(|c| matches!(c.run, Run::Control(Sheet::Instrument, _, _, 1)))
        .map(|c| c.id.to_string())
        .collect();
    assert!(left.len() > 150, "{}", left.len());
    for kind in Kind::ALL {
        let mut a = playing(kind)?;
        let undo = a.undo.len();
        for (i, c) in registry().list.iter().enumerate() {
            let Run::Control(sheet, group, label, 1) = c.run else {
                continue;
            };
            let touch = sheet == Sheet::Detail && group == "Touch";
            let own = matches!((sheet, label), (Sheet::Midi, "Preset" | "Listen"));
            if sheet != Sheet::Instrument && !touch && !own {
                continue;
            }
            if sheet == Sheet::Instrument && !controls::plays(kind, group, label) {
                let why = a.blocked_in(i, &a.layers());
                assert!(why.is_some_and(|w| w.contains("no such")), "{}", c.id);
                continue;
            }
            a.action(Tab(Page::Devices))?;
            if let (Kind::Parts, Some(why)) = (kind, a.missing(sheet, group, label)) {
                assert!(why.contains("type"), "{why}");
                let shown = (0..10).any(|n| {
                    build(&mut a, n).unwrap();
                    a.missing(sheet, group, label).is_none()
                });
                assert!(shown, "no type has {group} {label}");
            }
            if let Some(why) = a.missing(sheet, group, label) {
                assert!(why.contains("pad"), "{why}");
                let engine = KNOBS.iter().position(|k| k.contains(&label));
                sound(&mut a, engine.unwrap())?;
            }
            a.refresh_tools(740.);
            choose(&mut a, i, "Enter")?;
            let t = &a.panel.tools[a.panel.focus.unwrap()];
            assert_eq!((t.group, t.label.as_str()), (group, label), "{kind:?}");
            assert_eq!(a.sheet(), Some(sheet));
            assert_eq!(a.undo.len(), undo, "{} changed the song", c.id);
            left.remove(c.id.as_ref());
        }
    }
    assert!(left.is_empty(), "on no instrument: {left:?}");
    // Without such an instrument the palette says what to do.
    let a = fresh()?;
    let i = index("instrument.filter.cutoff");
    let why = a.blocked_in(i, &a.layers()).unwrap();
    assert!(why.contains("F4"), "{why}");
    Ok(())
}

#[test]
fn small_steps_keep_ctrl_and_enter_on_the_instrument_pages() -> Result<()> {
    let mut a = playing(Kind::Polysynth)?;
    let k = a.show_control(Sheet::Instrument, "Filter", "Cutoff")?;
    a.refresh_tools(740.);
    assert_eq!(a.panel.focus, Some(k));
    let cutoff = |a: &Studio| {
        let seq = a.now.session.tracks[0].sequence().unwrap();
        seq.patch.unwrap().get("filter.cutoff").unwrap()
    };
    let first = cutoff(&a);
    a.key(chord("Enter"), false)?;
    let coarse = cutoff(&a);
    assert!(coarse > first);
    a.key(chord("Shift+Enter"), false)?;
    let back = cutoff(&a);
    a.key(chord("Ctrl+Enter"), false)?;
    let fine = cutoff(&a);
    assert!(fine > back && fine - back < (coarse - first) / 2.);
    a.key(chord("Ctrl+Shift+Enter"), false)?;
    assert!(cutoff(&a) < fine && !a.overlay());
    // The palette has its other key here, and both everywhere else.
    a.key(chord("Ctrl+K"), false)?;
    assert!(a.overlay());
    a.key(chord("Esc"), false)?;
    a.action(Tab(Page::Tools(3)))?;
    a.refresh_tools(740.);
    a.key(chord("Ctrl+Enter"), false)?;
    assert!(a.overlay());
    a.key(chord("Esc"), false)?;
    // A key of the user's own makes small steps too, without Ctrl.
    let raise = index("instrument.raise-finely");
    a.desk.map.bind(raise, chord("F13"), false, Clash::Ask)?;
    a.show_control(Sheet::Instrument, "Filter", "Cutoff")?;
    a.refresh_tools(740.);
    let from = cutoff(&a);
    a.key(chord("F13"), false)?;
    let step = cutoff(&a) - from;
    assert!(step > 0. && step < (coarse - first) / 2.);
    Ok(())
}

#[test]
fn launcher_actions_run_from_the_palette_and_under_other_keys() -> Result<()> {
    let mut a = on(9)?;
    a.desk.height = 740.;
    let cue = |a: &Studio| {
        let lane = &a.now.session.tracks[0].lane;
        lane.slot(0).unwrap().cue().clone()
    };
    // Actions with keys, and settings that have none, both ways.
    let colour = cue(&a).color;
    choose(&mut a, index("launcher.color-next"), "Enter")?;
    assert_eq!(cue(&a).color, colour + 1);
    choose(&mut a, index("launcher.set.mode"), "Enter")?;
    assert_eq!(cue(&a).mode, Launch::Gate);
    choose(&mut a, index("launcher.set.mode"), "Shift+Enter")?;
    assert_eq!(cue(&a).mode, Launch::Trigger);
    choose(&mut a, index("launcher.set.legato"), "Enter")?;
    assert!(cue(&a).legato);
    a.key(chord("N"), false)?;
    a.type_text("Verse")?;
    a.key(chord("Enter"), false)?;
    assert_eq!(cue(&a).name, "Verse");
    // From another page they are listed with the way there.
    a.action(Tab(Page::Devices))?;
    let why = a.blocked_in(index("launcher.copy"), &a.layers());
    assert_eq!(why, Some("Open the clip launcher first"));
    a.action(Tab(Page::Tools(9)))?;
    a.refresh_tools(740.);

    // Letters may mean something else in the launcher, and can be moved.
    let copy = index("launcher.copy");
    a.desk.map.bind(copy, chord("S"), false, Clash::Ask)?;
    a.key(chord("S"), false)?;
    assert!(a.status.contains("copied"), "{}", a.status);
    assert_eq!(a.resolve(chord("Ctrl+C")).map(id), None);
    // A held key plays a gate clip until that key comes up, whichever it is.
    let (play, out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.live.base = Some(a.now.session.clone());
    a.play = Some(play);
    a.now.session.edit_slot(0, 0, |c: &mut Region| {
        c.set_cue(|c| c.mode = Launch::Gate);
    })?;
    a.rebuild()?;
    let launch = index("launcher.launch");
    a.desk.map.bind(launch, chord("F13"), false, Clash::Ask)?;
    a.key(chord("F13"), false)?;
    out.settle();
    assert!(a.live.running);
    a.key_up(Some(K::RETURN))?;
    assert_eq!(a.desk.held, Some(K::F13));
    a.key_up(Some(K::F13))?;
    assert_eq!(a.desk.held, None);
    a.key_up(Some(K::F13))?;
    // Runs from the palette have no key to hold, so the clip plays on.
    a.now.track = 0;
    choose(&mut a, launch, "Enter")?;
    assert_eq!(a.desk.held, None);
    a.live.running = false;
    a.play = None;
    Ok(())
}

#[test]
fn hints_name_launcher_actions_and_settings() -> Result<()> {
    use launch::Part as Spot;
    let mut a = on(9)?;
    let keys = |a: &Studio, part| explain(&a.view(), Grid(part)).map(|h| h.keys);
    for (part, want) in [
        (Spot::Arm(1), "A"),
        (Spot::Stop(0), "X"),
        (Spot::StopAll, "Shift+X"),
        (Spot::Back(0), "B"),
        (Spot::BackAll, "Shift+B"),
        (Spot::AddScene, "Shift+Insert"),
    ] {
        assert_eq!(keys(&a, part).as_deref(), Some(want), "{part:?}");
    }
    // Every setting stands for an action of the registry.
    for head in [false, true] {
        a.live.head = head;
        a.refresh_tools(740.);
        for k in 0..a.live.chips.len() {
            let h = explain(&a.view(), Grid(Spot::Chip(k)));
            assert!(h.is_some(), "{}", a.live.chips[k].label);
        }
    }
    Ok(())
}
