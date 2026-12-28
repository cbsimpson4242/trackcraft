// SPDX-License-Identifier: GPL-3.0-or-later
//! Several notes from one.
use super::{more::*, *};

pub(super) const FIRST: usize = 17;
pub(super) const SPREAD: usize = FIRST + 8;
const ORDER: usize = SPREAD + 1;
const SEED: usize = SPREAD + 2;
const KEY: usize = SPREAD + 3;
const VOICE: (i16, i16) = (0, 200);
pub(super) const SPECS: &[Spec] = &[
    pitch("1 pitch", 48, 4),
    percent("1 velocity", VOICE, 100),
    pitch("2 pitch", 48, 7),
    percent("2 velocity", VOICE, 100),
    pitch("3 pitch", 48, 12),
    percent("3 velocity", VOICE, 0),
    pitch("4 pitch", 48, 16),
    percent("4 velocity", VOICE, 0),
    pitch("5 pitch", 48, 19),
    percent("5 velocity", VOICE, 0),
    pitch("6 pitch", 48, 24),
    percent("6 velocity", VOICE, 0),
    pitch("7 pitch", 48, -12),
    percent("7 velocity", VOICE, 0),
    pitch("8 pitch", 48, -24),
    percent("8 velocity", VOICE, 0),
    spec("Played note", (0, 1), 1, 1, Show::Choice(OFF_ON)),
    percent("1 chance", (0, 100), 100),
    percent("2 chance", (0, 100), 100),
    percent("3 chance", (0, 100), 100),
    percent("4 chance", (0, 100), 100),
    percent("5 chance", (0, 100), 100),
    percent("6 chance", (0, 100), 100),
    percent("7 chance", (0, 100), 100),
    percent("8 chance", (0, 100), 100),
    spec("Spread", (0, 500), 0, 5, Show::Milliseconds),
    choice(
        "Spread order",
        &["As listed", "Low to high", "High to low", "By chance"],
    ),
    spec("Seed", (0, 999), 0, 1, Show::Number),
    choice("Follow key", &["Off", "Into the key", "Key notes"]),
];
pub(super) fn follows(d: &Device) -> bool {
    d.get(KEY) != 0
}
/// Every added note can wait for all before it.
pub(super) fn tail(d: &Device, unit: f64) -> Time {
    (d.get(SPREAD) as f64 * unit) as Time * 8
}
impl Device {
    /// Take the notes of a chord over the lowest of them as those that are
    /// added. Says how many there are.
    #[allow(dead_code)] // Classic has no page for this.
    pub fn learn(&mut self, chord: &[u8]) -> Result<usize> {
        let mut all = chord.to_vec();
        all.sort_unstable();
        all.dedup();
        ensure!(all.len() > 1, "Hold two notes or more to learn a chord");
        ensure!(all.len() <= 9, "A chord has up to nine notes here");
        ensure!(all[all.len() - 1] - all[0] <= 48, "This chord is too wide");
        for k in 0..8 {
            let step = all.get(k + 1).map(|key| (key - all[0]) as i16);
            let (pitch, velocity) = (k as u16 * 2, k as u16 * 2 + 1);
            if let Some(step) = step {
                self.put(pitch, step);
            }
            self.put(velocity, if step.is_some() { 100 } else { 0 });
        }
        if self.get(KEY) == 2 {
            // The chord is in semitones.
            self.put(KEY as u16, 0);
        }
        Ok(all.len() - 1)
    }
}

/// A key that is down, with the notes made from it and how late each is.
struct Root {
    id: u64,
    /// The last bit stands for the note itself.
    sounds: u16,
    late: [Time; 8],
}
pub(super) struct Many {
    v: [i16; SPECS.len()],
    seed: u64,
    clock: Clock,
    place: u64,
    held: Vec<Root>,
    later: Later,
}
impl Many {
    pub fn new(m: &Make) -> Self {
        Self {
            v: std::array::from_fn(|i| m.d.get(i)),
            seed: hash(m.seed, m.d.get(SEED) as u64),
            clock: m.clock.clone(),
            place: m.place,
            held: Vec::with_capacity(HELD),
            later: Later::new(),
        }
    }
    /// How long after `at` each of the notes in `sounds` comes.
    fn spread(&self, sounds: u16, at: Time, dice: u64) -> [Time; 8] {
        let mut late = [0; 8];
        let gap = Lasting::Time(self.v[SPREAD] as f64);
        if self.v[SPREAD] == 0 {
            return late;
        }
        let mut all = [(0i64, 0usize); 8];
        let mut n = 0;
        for k in (0..8).filter(|k| sounds >> k & 1 != 0) {
            let pitch = self.v[k * 2] as i64;
            let by = match self.v[ORDER] {
                1 => pitch,
                2 => -pitch,
                3 => (hash(dice, k as u64 + 90) >> 8) as i64,
                _ => 0,
            };
            all[n] = (by, k);
            n += 1;
        }
        all[..n].sort_unstable();
        // The note itself is the first of them.
        let first = Time::from(sounds >> 8 & 1);
        for (i, (_, k)) in all[..n].iter().enumerate() {
            late[*k] = gap.from(at, first + i as Time, &self.clock);
        }
        late
    }
}
impl Extra for Many {
    fn take(&mut self, e: Event, now: &Now, out: &mut Vec<Event>) {
        let v = &self.v;
        let on = e.act == Act::On;
        let dice = hash(self.seed, e.id);
        // Releases of notes that were left out must not multiply, and go to
        // the notes that were struck.
        let h = match e.act {
            Act::On if self.held.len() < HELD => {
                let lucky = |k: usize| below(hash(dice, k as u64), 100) < v[FIRST + k] as u64;
                let all = (0..8).filter(|k| v[k * 2 + 1] != 0 && lucky(*k));
                let sounds = all.map(|k| 1 << k).sum::<u16>() | u16::from(v[16] != 0) << 8;
                let late = self.spread(sounds, e.at, dice);
                let id = e.id;
                self.held.push(Root { id, sounds, late });
                self.held.len() - 1
            }
            Act::Off => match self.held.iter().position(|h| h.id == e.id) {
                Some(i) => i,
                None => return,
            },
            Act::Close => return out.push(e),
            _ => return,
        };
        let (sounds, late) = (self.held[h].sounds, self.held[h].late);
        if !on {
            self.held.remove(h);
        }
        if sounds >> 8 & 1 != 0 {
            out.push(e);
        }
        let of = now.key(e.at).filter(|_| on && self.v[KEY] != 0);
        for k in (0..8).filter(|k| sounds >> k & 1 != 0) {
            let (shift, level) = (self.v[k * 2] as i32, self.v[k * 2 + 1] as f32);
            let key = e.key as i32;
            let key = match of {
                Some(of) if self.v[KEY] == 2 => of.step(key, shift),
                Some(of) if (0..128).contains(&(key + shift)) => {
                    of.snap((key + shift) as u8, key::Pull::Nearest).into()
                }
                _ => key + shift,
            };
            let id = child(self.place, e.id, k as u64);
            let velocity = loud(e.velocity as f32 * level / 100.);
            let key = match u8::try_from(key) {
                Ok(key @ 0..=127) => key,
                _ if on => {
                    if late[k] > 0 {
                        self.held[h].sounds &= !(1 << k);
                    }
                    continue;
                }
                _ => e.key,
            };
            let key = if on { key } else { e.key };
            let note = Event {
                at: e.at + late[k],
                id,
                key,
                velocity,
                ..e
            };
            match (late[k], on) {
                (0, _) => out.push(note),
                (_, true) if self.later.room() => self.later.on(note),
                (_, true) => self.held[h].sounds &= !(1 << k),
                (_, false) => self.later.off(note.at, id),
            }
        }
    }
    fn due(&self) -> Option<Time> {
        self.later.due()
    }
    fn play(&mut self, t: Time, _: &Now, out: &mut Vec<Event>) {
        self.later.play(t, out);
    }
    fn idle(&self) -> bool {
        self.held.is_empty() && self.later.empty()
    }
    fn reset(&mut self) {
        self.held.clear();
        self.later.clear();
    }
    fn turn(&mut self, m: &Make) {
        self.v = std::array::from_fn(|i| m.d.get(i));
        self.seed = hash(m.seed, m.d.get(SEED) as u64);
    }
}
