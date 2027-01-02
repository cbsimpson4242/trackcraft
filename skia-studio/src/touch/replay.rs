// SPDX-License-Identifier: GPL-3.0-or-later
//! Recorded contacts, one in a line, for tests and for developers without a
//! touch screen. The program itself plays them only if it is started with the
//! name of such a file in `TRACKCRAFT_TOUCH_SCRIPT`. It goes on reading what is
//! added to the file, so another program can act as the hand:
//! ```text
//! # time in ms, what, finger pen or eraser, number, x, y, then as known:
//! # pressure from 0 to 1, tilt across and up in degrees, and `barrel`
//! 0   down finger 1 420 300
//! 16  move finger 1 428 300
//! 40  up   finger 1 430 300
//! 900 hover pen 1 500 320 0 12 -30 barrel
//! ```
//! Times count from when the lines were read. Fingers go through the queue of
//! the windowing library like real ones. It has no events for pens, so those
//! are handed over behind it.
use super::{Contact, Id, Kind, Phase};
use crate::lang::{own, Context};
use anyhow::Result;
use std::{
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    time::Duration,
};

/// The switch.
const SWITCH: &str = "TRACKCRAFT_TOUCH_SCRIPT";
/// So often the file is looked at.
const LOOKS: Duration = Duration::from_millis(30);
/// Stands for a screen of its own.
const DEVICE: i64 = 0x7463;

/// One line. None if it is empty or a remark.
pub fn line(text: &str) -> Result<Option<Contact>> {
    let text = text.split('#').next().unwrap_or("").trim();
    if text.is_empty() {
        return Ok(None);
    }
    let mut words = text.split_whitespace();
    let mut next = |what: &'static str| words.next().with_context(|| told!("{what} is missing", what));
    let at = Duration::from_millis(next("The time")?.parse()?);
    let phase = match next("What happens")? {
        "down" => Phase::Down,
        "move" => Phase::Move,
        "up" => Phase::Up,
        "cancel" => Phase::Cancel,
        "hover" => Phase::Hover,
        "away" => Phase::Away,
        x => bail!("{x} is nothing that a contact does", x = own(x)),
    };
    let kind = match next("Finger or pen")? {
        "finger" => Kind::Finger,
        "pen" => Kind::Pen,
        "eraser" => Kind::Eraser,
        x => bail!("{x} is no kind of contact", x = own(x)),
    };
    let id = next("The number")?.parse()?;
    let place = (next("x")?.parse()?, next("y")?.parse()?);
    let mut c = Contact::new(Id(DEVICE, id), kind, phase, place, at);
    let mut rest: Vec<&str> = words.collect();
    c.barrel = rest.last() == Some(&"barrel");
    rest.retain(|w| *w != "barrel");
    let rest: Vec<f32> = rest.iter().map(|w| w.parse()).collect::<Result<_, _>>()?;
    c.pressure = rest.first().copied();
    if let [_, across, up] = rest[..] {
        c.tilt = Some((across, up));
    }
    Ok(Some(c))
}
#[cfg(test)]
pub fn list(text: &str) -> Vec<Contact> {
    let all = text.lines().map(line).collect::<Result<Vec<_>>>();
    all.unwrap().into_iter().flatten().collect()
}

pub struct Replay {
    file: PathBuf,
    read: u64,
    /// The end of a line that is still being written.
    left: String,
    waiting: Vec<Contact>,
}
impl Replay {
    pub fn wanted() -> Option<Self> {
        let file = std::env::var_os(SWITCH)?.into();
        eprintln!("Contacts are read from a file, as {SWITCH} is set");
        Some(Self {
            file,
            read: 0,
            left: String::new(),
            waiting: vec![],
        })
    }
    fn more(&mut self, now: Duration) -> Result<()> {
        let mut file = std::fs::File::open(&self.file)?;
        file.seek(SeekFrom::Start(self.read))?;
        self.read += file.read_to_string(&mut self.left)? as u64;
        let Some(end) = self.left.rfind('\n') else {
            return Ok(());
        };
        let rest = self.left.split_off(end + 1);
        for text in std::mem::replace(&mut self.left, rest).lines() {
            match line(text) {
                Ok(c) => self.waiting.extend(c.map(|c| Contact {
                    at: c.at + now,
                    ..c
                })),
                Err(e) => eprintln!("{text}: {e:#}"),
            }
        }
        Ok(())
    }
    /// How long to wait for the next contact, or to look for new lines.
    pub fn rest(&self, now: Duration) -> Duration {
        let next = self.waiting.iter().map(|c| c.at.saturating_sub(now)).min();
        next.map_or(LOOKS, |t| t.min(LOOKS))
    }
    /// Contacts whose time has come. A picture is needed only if there are some.
    pub fn due(&mut self, now: Duration) -> Vec<Contact> {
        // A file that is not there yet may come.
        let _ = self.more(now);
        let (due, later) = self.waiting.drain(..).partition(|c| c.at <= now);
        self.waiting = later;
        due
    }
}
/// Put a finger into the queue of the windowing library, as a share of a window
/// of that `size`. False if it has no such event.
pub fn push(c: &Contact, size: (f32, f32)) -> bool {
    use sdl2::sys::{SDL_Event, SDL_EventType as Type, SDL_PushEvent, SDL_TouchFingerEvent};
    let kind = match (c.kind, c.phase) {
        (Kind::Finger, Phase::Down) => Type::SDL_FINGERDOWN,
        (Kind::Finger, Phase::Move) => Type::SDL_FINGERMOTION,
        (Kind::Finger, Phase::Up) => Type::SDL_FINGERUP,
        _ => return false,
    };
    let mut e = SDL_Event {
        tfinger: SDL_TouchFingerEvent {
            type_: kind as u32,
            timestamp: c.at.as_millis() as u32,
            touchId: c.id.0,
            fingerId: c.id.1,
            x: c.x / size.0,
            y: c.y / size.1,
            dx: 0.,
            dy: 0.,
            pressure: c.pressure.unwrap_or(1.),
            windowID: 0,
        },
    };
    // SAFETY: the library copies the event, which is complete.
    unsafe { SDL_PushEvent(&mut e) >= 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window waits for as long as this says, and draws only what is due.
    #[test]
    fn a_script_only_wakes_the_window_for_its_contacts() -> Result<()> {
        use std::io::Write;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("hand");
        let mut r = Replay {
            file: file.clone(),
            read: 0,
            left: String::new(),
            waiting: vec![],
        };
        let ms = Duration::from_millis;
        // No such file yet, and then nothing in it.
        for t in 0..5 {
            assert!(r.due(ms(t * 30)).is_empty());
            assert_eq!(r.rest(ms(t * 30)), LOOKS);
            std::fs::write(&file, "")?;
        }
        let mut f = std::fs::OpenOptions::new().append(true).open(&file)?;
        write!(f, "0 down finger 1 10 20\n12 move finger 1 11 20\n500 up finger 1 1")?;
        let now = ms(1_000);
        let first = r.due(now);
        assert_eq!(first.len(), 1);
        assert_eq!((first[0].phase, first[0].at), (Phase::Down, now));
        assert_eq!(r.rest(now), ms(12));
        assert_eq!(r.rest(now + ms(20)), Duration::ZERO);
        assert_eq!(r.due(now + ms(20)).len(), 1);
        // The last line is not complete.
        assert_eq!(r.rest(now + ms(20)), LOOKS);
        writeln!(f, "1 20")?;
        assert!(r.due(now + ms(40)).is_empty());
        assert_eq!(r.rest(now + ms(40)), LOOKS);
        assert_eq!(r.due(now + ms(540))[0].phase, Phase::Up);
        Ok(())
    }
}
