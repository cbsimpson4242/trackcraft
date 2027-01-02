// SPDX-License-Identifier: GPL-3.0-or-later
//! What moves by itself: levels, loudness, gain reduction, the position, how
//! busy the engine is and how far a piece of work has come. Each is a value
//! that can be asked for, in words and with its unit. Nobody is told of every
//! change. What matters is said once, when it crosses a line, see `news.rs`.
use super::{
    model::{Sheet, Way},
    names::{room, Room, QUIET},
    tree::{Node, Number, Role},
    *,
};
use mixer::{Lane, Level, Part};

/// The top of every meter, in decibels.
const TOP: f64 = 6.;
/// Below this a level counts as silence, as on the screen.
const SILENT: f32 = 0.002;

fn decibels(gain: f32) -> f64 {
    20. * f64::from(gain.max(1e-5)).log10()
}
fn words(gain: f32) -> String {
    match gain < SILENT {
        true => say("silent").into(),
        false => say::value(&told!("{level:.1} dB", level = decibels(gain))),
    }
}
fn units(x: f32) -> String {
    match x < -99. {
        true => say("nothing measured").into(),
        false => told!("{level} LUFS", level = say::value(&told!("{x:.1}", x))),
    }
}
/// A level as it is asked for.
pub(super) fn told(l: &Level) -> String {
    let peak = words(l.peak);
    let held = told!("highest lately {level}", level = words(l.hold));
    let mean = told!("average {level}", level = words(l.rms));
    let quiet = l.hold < SILENT;
    say::list([
        peak.as_str(),
        if quiet { "" } else { &held },
        if quiet { "" } else { &mean },
        if l.clip { say("clipped") } else { "" },
    ])
}
/// The part of a piece of work that is done, and what it is, if a line of the
/// status tells of one.
pub(super) fn share(status: &str) -> Option<(String, u32)> {
    let text = say::status(status);
    let at = text.find('%')?;
    // Some languages have a space before the sign.
    let end = text[..at].trim_end().len();
    let digits = text[..end].chars().rev().take_while(char::is_ascii_digit).count();
    let n = text[end - digits..end].parse().ok().filter(|n| *n <= 100)?;
    let what = format!("{}{}", text[..end - digits].trim_end(), &text[at + 1..]);
    let what = what.trim().trim_end_matches([',', ':', '.', '…']).trim_end();
    Some((if what.is_empty() { say("Work") } else { what }.into(), n))
}

struct Meter<'a> {
    key: String,
    role: Role,
    name: lang::Name<'a>,
    about: &'static str,
    value: String,
    number: [f64; 3],
}

impl Studio {
    fn meter(&self, s: &mut Sheet, rooms: &[Room], area: Option<&Hit>, m: Meter<'_>) {
        // The same track can be in view more than once.
        if s.known(&m.key).is_some() {
            return;
        }
        let parent = s.rooms(rooms);
        let mut n = Node::new(s.mark(&m.key), m.role, m.name);
        let [low, high, now] = m.number;
        (n.about, n.value, n.moves) = (say(m.about).into(), m.value, true);
        n.number = Some(Number {
            low,
            high,
            step: 0.,
            now: now.clamp(low, high),
        });
        n.area = area.map(|h| s.area_of([h.x, h.y, h.w, h.h]));
        s.put(parent, n, Way::None);
    }
    fn level_meter(&self, s: &mut Sheet, rooms: &[Room], h: Option<&Hit>, l: &Level, name: &'static str) {
        let m = Meter {
            key: format!("meter {name} {}", rooms.last().map_or("", |r| &r.key)),
            role: Role::Level,
            name: lang::Name::Word(name),
            about: "How loud it is now. 0 decibels is full scale",
            value: told(l),
            number: [QUIET, TOP, decibels(l.peak)],
        };
        self.meter(s, rooms, h, m);
    }
    /// The meters that are in view in these spots.
    pub(super) fn tell_meters(&self, s: &mut Sheet, hits: &[Hit]) {
        for h in hits {
            match h.action {
                Action::Strip(Part::Clip(n)) => self.strip_meters(s, h, usize::from(n)),
                Action::Volume(i) if !self.layout.mixing() => {
                    if let Some(l) = self.mixer.tracks.get(i) {
                        self.level_meter(s, &self.row_room(i), None, l, "Level");
                    }
                }
                Action::Master => {
                    let bar = [room("bar", Role::Panel, "Transport")];
                    let strip = self.mixer_shown() && h.y > crate::workspace::TOP;
                    if !strip {
                        self.level_meter(s, &bar, None, &self.mixer.master, "Master level");
                        self.tell_position(s, &bar);
                    }
                }
                Action::Strip(Part::Loud) => self.loudness(s),
                _ => {}
            }
        }
    }
    fn strip_meters(&self, s: &mut Sheet, h: &Hit, n: usize) {
        let rooms = self.strip_room(n);
        let own = self.mixer.strips.get(n);
        let l = own.map_or(self.mixer.master, |x| self.mixer.level(x.lane));
        self.level_meter(s, &rooms, Some(h), &l, "Level");
        if let Some(cut) = l.cut {
            self.meter(s, &rooms, None, Meter {
                key: format!("cut {n}"),
                role: Role::Level,
                name: lang::Name::Word("Gain reduction"),
                about: "How far the first dynamics device turns it down now",
                value: say::value(&told!("{cut:.1} dB", cut)),
                number: [0., 60., cut.into()],
            });
        }
        // The master has lines of its own for these.
        if own.is_none() || !self.strips_look().tall {
            return;
        }
        if let Some(x) = l.short {
            self.meter(s, &rooms, None, loud(format!("short {n}"), "Loudness", SHORT, x));
        }
        if let Some(t) = l.top {
            let mut m = loud(format!("true {n}"), "True peak", TRUE, decibels(t) as f32);
            m.value = words(t);
            self.meter(s, &rooms, None, m);
        }
    }
    /// The loudness of the mix.
    fn loudness(&self, s: &mut Sheet) {
        let rooms = self.strip_room(self.mixer.strips.len());
        let l = self.mixer.loud;
        let whole = "Loudness of the whole mix since the measuring began";
        for (name, about, x) in [
            ("Short loudness", SHORT, l.short),
            ("Integrated loudness", whole, l.integrated),
        ] {
            self.meter(s, &rooms, None, loud(name.into(), name, about, x));
        }
        let mut m = loud("True peak".into(), "True peak", TRUE, l.peak);
        m.value = match l.peak < -99. {
            true => say("silent").into(),
            false => say::value(&told!("{level:.1} dB", level = l.peak)),
        };
        self.meter(s, &rooms, None, m);
    }
    fn tell_position(&self, s: &mut Sheet, bar: &[Room]) {
        let own = &self.now.session;
        let seconds = self.cursor as f64 / f64::from(session::RATE);
        let (minutes, rest) = ((seconds / 60.) as usize, seconds % 60.);
        let end = (self.song() as f64 / f64::from(session::RATE)).max(seconds);
        self.meter(s, bar, None, Meter {
            key: "position".into(),
            role: Role::Progress,
            name: lang::Name::Word("Position"),
            about: "How far the song has come",
            value: counted!(
                minutes,
                "{place}, {n} minute {seconds} seconds",
                "{place}, {n} minutes {seconds} seconds",
                place = say::frame(own, self.cursor),
                seconds = told!("{number:.1}", number = rest)
            ),
            number: [0., end, seconds],
        });
    }
    /// What belongs to the status line: the engine, and the work that goes on.
    pub(super) fn tell_work(&self, s: &mut Sheet, bar: &[Room]) -> bool {
        if let Some(r) = self.load_shown() {
            let late = match r.late {
                0 => String::new(),
                n => told!("{blocks} late", blocks = say::count(n as usize, "block")),
            };
            let value = say::list([
                &*told!("{number:.0} percent", number = r.now * 100.),
                &told!("at most {number:.0} percent", number = r.peak * 100.),
                &late,
            ]);
            self.meter(s, bar, None, Meter {
                key: "engine load".into(),
                role: Role::Level,
                name: lang::Name::Word("Load of the engine"),
                about: "The part of its time that the mix takes, or what you play if that is more",
                value,
                number: [0., 100., f64::from(r.now) * 100.],
            });
        }
        let work = share(&self.status).filter(|_| self.works());
        let Some((what, n)) = work else { return false };
        self.meter(s, bar, None, Meter {
            key: "work".into(),
            role: Role::Progress,
            name: lang::Name::Own(&what),
            about: "How much of it is done",
            value: told!("{number} percent", number = n),
            number: [0., 100., n.into()],
        });
        true
    }
    /// Something is being worked on that says how far it is.
    pub(super) fn works(&self) -> bool {
        self.busy() || self.job.is_some() || self.splitting() || self.exchange_pending()
    }
    /// What went over full scale and has not been cleared.
    pub(super) fn clipped(&self) -> Vec<String> {
        let tracks = self.mixer.tracks.iter().enumerate();
        let tracks = tracks.filter(|(_, l)| l.clip).map(|(i, _)| self.track_name(i));
        let buses = self.mixer.buses.iter().filter(|b| b.1.clip);
        let named = |id: u16| {
            let all = &self.now.session.routing.buses;
            all.iter().find(|b| b.id == id).map(|b| b.name.clone())
        };
        let buses = buses.filter_map(|b| named(b.0));
        let inner = self.mixer.inner.iter().filter(|l| l.1.clip);
        let inner = inner.filter_map(|(lane, _)| {
            let own = self.mixer.strips.iter().find(|s| s.lane == *lane)?;
            matches!(lane, Lane::Layer(..) | Lane::Pad(..)).then(|| own.name.clone())
        });
        let master = self.mixer.master.clip.then(|| say("Master").to_string());
        master.into_iter().chain(buses).chain(tracks).chain(inner).collect()
    }
    /// How often the sound had gaps: blocks that the engine was late with, and
    /// those that the device tells of.
    pub(super) fn gaps(&self) -> u64 {
        self.load_shown().map_or(0, |r| r.late)
    }
}
const SHORT: &str = "Loudness of the last three seconds";
const TRUE: &str = "The highest level between the samples since the marks were cleared";

fn loud(key: String, name: &'static str, about: &'static str, x: f32) -> Meter<'static> {
    Meter {
        key,
        role: Role::Level,
        name: lang::Name::Word(name),
        about,
        value: units(x),
        number: [QUIET, TOP, x.into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_work_are_told_in_words_with_their_units() {
        let mut l = Level::default();
        assert_eq!(told(&l), "silent");
        (l.peak, l.hold, l.rms) = (0.5, 1.2, 0.25);
        l.clip = true;
        let want = "-6 decibels, highest lately 1.6 decibels, average -12 decibels, clipped";
        assert_eq!(told(&l), want);
        assert_eq!(units(-14.25), "-14.2 LUFS");
        assert_eq!(units(f32::NEG_INFINITY), "nothing measured");
        let of = |s: &str| share(s).map(|(a, n)| format!("{a}: {n}"));
        assert_eq!(of("Exporting Song.wav • 42%").unwrap(), "Exporting Song.wav: 42");
        assert_eq!(of("7%").unwrap(), "Work: 7");
        assert_eq!((of("Ready"), of("x 250%")), (None, None));
    }
}
