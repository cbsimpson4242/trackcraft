// SPDX-License-Identifier: GPL-3.0-or-later
//! Other pitches for the keys: a map from each note of the octave to another,
//! and tunings with a value in cents for every note.
use super::{more::*, *};

/// The top choice of a map leaves the note out.
const TO: [&str; 13] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B", "Silent",
];
const fn to(name: &'static str, own: i16) -> Spec {
    spec(name, (0, 12), own, 1, Show::Choice(&TO))
}
pub(super) const MAP: &[Spec] = &[
    to("C to", 0),
    to("C# to", 1),
    to("D to", 2),
    to("D# to", 3),
    to("E to", 4),
    to("F to", 5),
    to("F# to", 6),
    to("G to", 7),
    to("G# to", 8),
    to("A to", 9),
    to("A# to", 10),
    to("B to", 11),
    choice("Octave", &["Nearest", "Same"]),
    choice("Counts from", &["C", "Project key"]),
];
/// The map lies on the root of the project's key instead of C, and a tuning
/// has its root there.
pub(super) const MAP_FOLLOW: usize = 13;
pub(super) const FOLLOW: usize = 16;

/// Settings before the twelve notes.
pub const NOTES: usize = 4;
/// The tuning that the twelve values describe, and the one of a file.
pub const OWN: usize = 6;
pub const FILE: usize = 7;
pub const TUNINGS: [&str; 8] = [
    "Equal",
    "Just",
    "Pythagorean",
    "Meantone 1/4",
    "Werckmeister 3",
    "Quarter tones",
    "Own",
    "Scala file",
];
const fn cents(name: &'static str) -> Spec {
    spec(name, (-2000, 2000), 0, 10, Show::Tenths)
}
pub(super) const RETUNE: &[Spec] = &[
    choice("Tuning", &TUNINGS),
    choice("Root", &KEYS),
    percent("Amount", (0, 100), 100),
    cents("All notes"),
    cents("Root + 0"),
    cents("Root + 1"),
    cents("Root + 2"),
    cents("Root + 3"),
    cents("Root + 4"),
    cents("Root + 5"),
    cents("Root + 6"),
    cents("Root + 7"),
    cents("Root + 8"),
    cents("Root + 9"),
    cents("Root + 10"),
    cents("Root + 11"),
    choice("Root from", FROM),
];
/// Pitches above the root as fractions, for the tunings that have them. The
/// others follow from the size of their fifths.
const JUST: [(f64, f64); 12] = [
    (1., 1.),
    (16., 15.),
    (9., 8.),
    (6., 5.),
    (5., 4.),
    (4., 3.),
    (45., 32.),
    (3., 2.),
    (8., 5.),
    (5., 3.),
    (16., 9.),
    (15., 8.),
];
/// Thousandths of a cent away from equal steps, for the notes above the root.
pub fn preset(which: usize) -> [i32; 12] {
    let fifth = 1200. * 1.5f64.xlog2();
    let round = |i: usize, c: f64| {
        let off = (c - 100. * i as f64 + 600.).rem_euclid(1200.) - 600.;
        (off * 1000.).round() as i32
    };
    // Fifths up from the root to each note: from three down to eight up.
    let up = |i: usize| (i as i32 * 7 + 3).rem_euclid(12) - 3;
    std::array::from_fn(|i| match which {
        1 => round(i, 1200. * (JUST[i].0 / JUST[i].1).xlog2()),
        2 => round(i, fifth * up(i) as f64),
        // Four fifths make a pure third.
        3 => round(i, 300. * 5f64.xlog2() * up(i) as f64),
        4 => {
            // Four of the twelve fifths are narrow by a quarter of a comma:
            // C-G, G-D, D-A and B-F#.
            let comma = 12. * fifth - 8400.;
            let k = up(i);
            let narrow = match k {
                k if k < 0 => 0,
                0..=3 => k,
                4 | 5 => 3,
                _ => 4,
            };
            round(i, fifth * k as f64 - narrow as f64 * comma / 4.)
        }
        _ => 0,
    })
}

/// A scale of any number of notes, as files describe them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScaleFile {
    pub name: String,
    /// Thousandths of a cent above the root. The last one is where the scale
    /// begins again.
    pub steps: Vec<i32>,
}
impl ScaleFile {
    /// Most notes in a scale, and the largest file.
    const MOST: usize = 128;
    pub const MAX_FILE: u64 = 1 << 16;
    pub(super) fn valid(&self) -> bool {
        (1..=Self::MOST).contains(&self.steps.len())
            && self.name.chars().count() <= 200
            && self.steps.iter().all(|c| c.unsigned_abs() <= 12_000_000)
            && self.steps.last().is_some_and(|c| *c >= 1000)
    }
    /// Read a Scala file: a description, a count, and that many pitches as
    /// fractions or, with a point, in cents.
    pub fn from_scl(data: &[u8]) -> Result<Self> {
        ensure!(
            data.len() as u64 <= Self::MAX_FILE,
            "Scale file is too large"
        );
        let text = String::from_utf8_lossy(data);
        let text = text.trim_start_matches('\u{feff}');
        let mut lines = text.lines().filter(|l| !l.starts_with('!'));
        let name = lines.next().context("Empty scale file")?.trim();
        let count = lines.next().and_then(|l| l.split_whitespace().next());
        let count: usize = count
            .and_then(|c| c.parse().ok())
            .context("Not a Scala scale file")?;
        ensure!(
            (1..=Self::MOST).contains(&count),
            "A scale needs 1 to {what} notes, this one has {count}",
            what = Self::MOST,
            count
        );
        let mut steps = vec![];
        for i in 1..=count {
            let line = lines
                .next()
                .with_context(|| told!("Note {i} is missing", i))?;
            let word = line.split_whitespace().next().unwrap_or_default();
            let cents = Self::pitch(word).with_context(|| told!("Note {i} is no pitch", i))?;
            steps.push((cents * 1000.).round() as i32);
        }
        let name = name.chars().filter(|c| !c.is_control()).take(80).collect();
        let out = Self { name, steps };
        ensure!(out.valid(), "This scale does not lead up to a higher note");
        Ok(out)
    }
    fn pitch(word: &str) -> Option<f64> {
        let cents = if word.contains('.') {
            word.parse::<f64>().ok()?
        } else {
            let (a, b) = word.split_once('/').unwrap_or((word, "1"));
            let (a, b): (u64, u64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
            if a == 0 || b == 0 {
                return None;
            }
            1200. * (a as f64 / b as f64).xlog2()
        };
        (cents.is_finite() && cents.abs() <= 12_000.).then_some(cents)
    }
}

/// Thousandths of a cent above the lowest key at which a key sounds.
#[cfg(test)]
pub fn pitch_of(d: &Device, key: u8) -> i64 {
    pitch_from(d, key, None)
}
/// The same with a root from elsewhere in place of the one in the settings.
pub fn pitch_from(d: &Device, key: u8, root: Option<u8>) -> i64 {
    let mut plain = Plain::new(d);
    if let Some(root) = root {
        plain.root = near(root.into());
    }
    plain.at(key)
}
/// The root next to middle C.
fn near(root: i64) -> i64 {
    60 + root - if root > 6 { 12 } else { 0 }
}
/// The root of the project's key, if a map or a tuning lies there.
pub fn root_of(d: &Device, key: Option<key::Key>) -> Option<u8> {
    let follows = matches!(d.kind, Kind::NoteMap | Kind::Retune) && more::follows(d);
    key.filter(|_| follows).map(|k| k.root)
}
/// What a tuning says about each of the twelve notes above its root, in
/// tenths of a cent. Other scales have no such values.
pub fn twelve(d: &Device) -> Option<[i16; 12]> {
    match d.get(0) as usize {
        OWN => Some(std::array::from_fn(|i| d.get(NOTES + i))),
        which @ 0..=4 => Some(preset(which).map(|c| (c as f64 / 100.).round() as i16)),
        _ => None,
    }
}
pub(super) struct Plain {
    root: i64,
    amount: i64,
    all: i64,
    /// Steps above the root and the period, in thousandths of a cent.
    steps: Vec<i64>,
    period: i64,
}
impl Plain {
    fn new(d: &Device) -> Self {
        let mut out = Self {
            root: 0,
            amount: 0,
            all: 0,
            steps: Vec::with_capacity(ScaleFile::MOST),
            period: 0,
        };
        out.fill(d);
        out
    }
    /// Work it out again. Takes no memory.
    fn fill(&mut self, d: &Device) {
        let steps = &mut self.steps;
        let even = |steps: &mut Vec<i64>, n: i64, step: i64| {
            steps.clear();
            steps.extend((0..n).map(|i| i * step));
        };
        even(steps, 12, 100_000);
        let mut period = 1_200_000;
        match d.get(0) as usize {
            5 => even(steps, 24, 50_000),
            OWN => {
                for (i, s) in steps.iter_mut().enumerate() {
                    *s += d.get(NOTES + i) as i64 * 100;
                }
            }
            FILE => {
                if let Some(scale) = &d.scale {
                    let (last, all) = scale.steps.split_last().unwrap_or((&1_200_000, &[]));
                    period = *last as i64;
                    steps.clear();
                    steps.push(0);
                    steps.extend(all.iter().map(|c| *c as i64));
                }
            }
            which => {
                for (s, off) in steps.iter_mut().zip(preset(which)) {
                    *s += off as i64;
                }
            }
        }
        // The root next to middle C keeps its pitch.
        self.root = near(d.get(1).into());
        self.amount = d.get(2) as i64;
        self.all = d.get(3) as i64 * 100;
        self.period = period;
    }
    fn at(&self, key: u8) -> i64 {
        let n = self.steps.len() as i64;
        let up = key as i64 - self.root;
        let pitch = self.steps[up.rem_euclid(n) as usize] + up.div_euclid(n) * self.period;
        let plain = up * 100_000;
        self.root * 100_000 + plain + (pitch - plain) * self.amount / 100 + self.all
    }
}

pub(super) enum Tuning {
    /// Where notes go, whether they stay in their octave, and whether the map
    /// follows the project.
    Map([i16; 12], bool, bool),
    Retune {
        plain: Plain,
        /// The root of the settings, if it is not the one of the project.
        own: i64,
        follow: bool,
        /// Notes that sound now, with the keys they were given.
        given: Vec<(u64, u8)>,
    },
}
impl Tuning {
    pub fn new(m: &Make) -> Self {
        if m.d.kind == Kind::NoteMap {
            let to = std::array::from_fn(|i| m.d.get(i));
            return Self::Map(to, m.on(12), m.on(MAP_FOLLOW));
        }
        let plain = Plain::new(m.d);
        Self::Retune {
            own: plain.root,
            follow: m.on(FOLLOW),
            plain,
            given: Vec::with_capacity(HELD),
        }
    }
}
impl Extra for Tuning {
    fn take(&mut self, mut e: Event, now: &Now, out: &mut Vec<Event>) {
        match self {
            Self::Map(to, same, follow) if e.act == Act::On => {
                let root = now
                    .key(e.at)
                    .filter(|_| *follow)
                    .map_or(0, |k| k.root as i32);
                let key = e.key as i32;
                let class = (key - root).rem_euclid(12);
                let to = to[class as usize] as i32;
                if to == 12 {
                    return;
                }
                let mut by = to - class;
                if !*same {
                    by = (by + 6).rem_euclid(12) - 6;
                    // Six down is six up, so that both ways are the same map.
                    by = if by == -6 && class < to { 6 } else { by };
                }
                if let Ok(key @ 0..=127) = u8::try_from(key + by) {
                    out.push(Event { key, ..e });
                }
            }
            Self::Retune {
                plain,
                own,
                follow,
                given,
            } if e.act == Act::On => {
                let of = now.key(e.at).filter(|_| *follow);
                plain.root = of.map_or(*own, |k| self::near(k.root.into()));
                let pitch = plain.at(e.key & 127);
                let near = (pitch + 50_000).div_euclid(100_000);
                // An instrument has one voice for a key. Where two pitches lie
                // next to one key, the second one gets a neighbour's.
                let free =
                    |k: &i64| (0..128).contains(k) && !given.iter().any(|g| g.1 as i64 == *k);
                let up = if pitch >= near * 100_000 { 1 } else { -1 };
                let tries = [near, near + up, near - up, near + 2 * up, near - 2 * up];
                let inside = |k: &i64| (0..128).contains(k);
                let Some(key) = tries.into_iter().find(free).or(Some(near).filter(inside)) else {
                    return;
                };
                let cents = (pitch - key * 100_000 + 500).div_euclid(1000);
                e.shade.cents = e.shade.cents.saturating_add(cents as i16);
                if given.len() < HELD {
                    given.push((e.id, key as u8));
                }
                out.push(Event {
                    key: key as u8,
                    ..e
                });
            }
            Self::Retune { given, .. } => {
                if let Some(i) = given.iter().position(|g| g.0 == e.id && e.act == Act::Off) {
                    given.swap_remove(i);
                }
                out.push(e);
            }
            _ => out.push(e),
        }
    }
    fn due(&self) -> Option<Time> {
        None
    }
    fn play(&mut self, _: Time, _: &Now, _: &mut Vec<Event>) {}
    fn idle(&self) -> bool {
        match self {
            Self::Map(..) => true,
            Self::Retune { given, .. } => given.is_empty(),
        }
    }
    fn reset(&mut self) {
        if let Self::Retune { given, .. } = self {
            given.clear();
        }
    }
    fn turn(&mut self, m: &Make) {
        match self {
            Self::Map(..) => *self = Self::new(m),
            Self::Retune {
                plain, own, follow, ..
            } => {
                plain.fill(m.d);
                (*own, *follow) = (plain.root, m.on(FOLLOW));
            }
        }
    }
}
