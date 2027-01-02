// SPDX-License-Identifier: GPL-3.0-or-later
//! What the program says about delays whose loop needs more time than is set,
//! and about reverbs with devices in their loop. Such a delay keeps to the
//! shortest time there is; see `sound/rounds.rs`. In such a reverb a round takes
//! longer where no line is long enough; see `sound/rooms.rs`.
use crate::{
    audio::sound::Module,
    session::{Bpm, Rate, Session},
};
use std::collections::HashSet;

/// For the page of the device.
pub fn note(m: &Module, bpm: Bpm, rate: Rate) -> Option<(String, bool)> {
    if let Some([ms, more]) = m.round(rate).filter(|_| m.held()) {
        let mut text = format!("Its loop goes round every {ms:.0} ms");
        if counts(more) {
            text += &format!(", {more:.1} ms of it for the devices inside");
        }
        return Some((text, false));
    }
    let least = m.too_short(bpm.f64(), rate)?;
    let text = format!("Held at {least:.1} ms, as its loop needs that");
    Some((text, true))
}
/// Whether so many milliseconds are worth a word.
fn counts(more: f64) -> bool {
    more >= 0.05
}
/// Every delay that is held and every reverb whose rounds got longer, by what it
/// is on, its number and that time to the microsecond, with a line to show.
fn held(s: &Session) -> Vec<((usize, String, u16, u64), String)> {
    let mut all = vec![];
    let mut look = |owner: usize, way: String, name: &str, list: &[Module]| {
        fn walk(list: &[Module], f: &mut dyn FnMut(&Module)) {
            for m in list.iter().filter(|m| m.on) {
                f(m);
                m.chains.iter().for_each(|c| walk(c, f));
            }
        }
        walk(list, &mut |m| {
            if let Some([ms, more]) = m.round(s.chosen).filter(|r| m.held() && counts(r[1])) {
                let text = format!(
                    "{} on {name} goes round every {ms:.0} ms, as the devices in its loop need {more:.1} ms",
                    m.title()
                );
                all.push(((owner, way.clone(), m.id, (more * 1000.) as u64), text));
            }
            if let Some(ms) = m.too_short(s.bpm.f64(), s.chosen) {
                let text = format!(
                    "{} on {name} repeats every {ms:.1} ms, as fast as the devices in its loop let it",
                    m.title()
                );
                all.push(((owner, way.clone(), m.id, (ms * 1000.) as u64), text));
            }
        });
    };
    for (i, t) in s.tracks.iter().enumerate() {
        for (way, on, l) in t.lane.walk() {
            if on && l.sound.enabled {
                look(i, format!("{way:?}"), &t.lane.name, &l.sound.modules);
            }
        }
    }
    for b in s.routing.buses.iter().filter(|b| b.effects.enabled) {
        let owner = s.tracks.len() + b.id as usize;
        look(owner, String::new(), &b.name, &b.effects.modules);
    }
    all
}
/// What to say after an edit that made a delay slower than it is set, or the
/// rounds of a reverb longer.
pub fn slowed(old: &Session, new: &Session) -> Option<String> {
    let new = held(new);
    if new.is_empty() {
        return None;
    }
    let old: HashSet<_> = held(old).into_iter().map(|h| h.0).collect();
    new.into_iter().find(|h| !old.contains(&h.0)).map(|h| h.1)
}
