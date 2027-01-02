// SPDX-License-Identifier: GPL-3.0-or-later
//! A click on every beat, over what is played. It is added after the master
//! and only on the way to a device, so no export, stem or take has it. It can be
//! written to a file of its own, sample by sample as it is heard.
//!
//! How it sounds belongs to the program: `Style` has the sounds, the level and
//! the accents of every meter. All sounds are worked out from the frames since
//! the beat alone, so it makes no difference where a block begins.
use super::*;
use crate::audio::exact::Exact;

/// Length of one click, and the two pitches of the first sound.
fn length(rate: Rate) -> u64 {
    rate.u64() / 25
}
const HIGH: f64 = 1_760.;
const LOW: f64 = 1_174.7;
/// The largest meter.
pub const BEATS: usize = 32;
/// Decibels of the level, at least and at most.
pub const LEVELS: (i32, i32) = (-24, 6);

/// What a click sounds like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sound {
    #[default]
    Beep,
    Wood,
    Stick,
    Ping,
    Thump,
}
impl Sound {
    pub const ALL: [Self; 5] = [Self::Beep, Self::Wood, Self::Stick, Self::Ping, Self::Thump];
    pub fn name(self) -> &'static str {
        match self {
            Self::Beep => "Beep",
            Self::Wood => "Wood",
            Self::Stick => "Stick",
            Self::Ping => "Ping",
            Self::Thump => "Thump",
        }
    }
    /// So many frames after the beat, on a high or a low pitch. Exactly nothing
    /// from its length on.
    fn at(self, since: u64, high: bool, rate: Rate) -> f64 {
        let long = length(rate);
        if since >= long {
            return 0.;
        }
        let t = since as f64 / rate.f64();
        let left = 1. - since as f64 / long as f64;
        let wave = |hertz: f64| (t * hertz * std::f64::consts::TAU).xsin();
        let by = |low: f64, up: f64| if high { up } else { low };
        match self {
            Self::Beep => wave(by(LOW, HIGH)) * left.powi(2),
            // Two tones that do not fit each other, and are gone at once.
            Self::Wood => {
                let f = by(620., 930.);
                (wave(f) + 0.6 * wave(f * 1.53)) * left.powi(7)
            }
            // Noise, brighter on the high pitch.
            Self::Stick => {
                let hiss = |n: u64| {
                    let x = (n as u32).wrapping_mul(0x9E37_79B9);
                    let x = (x ^ x >> 15).wrapping_mul(0x85EB_CA77);
                    f64::from(x >> 8) / f64::from(1u32 << 23) - 1.
                };
                let mixed = |n: u64| hiss(n) + by(1., -1.) * hiss(n.saturating_sub(1));
                // The noise is that of the rate of files, between its frames.
                let at = since as f64 / rate.times();
                let (n, part) = (at as u64, at.fract());
                let x = match part > 0. {
                    true => mixed(n) * (1. - part) + mixed(n + 1) * part,
                    false => mixed(n),
                };
                0.8 * x * left.powi(12)
            }
            Self::Ping => {
                let f = by(2_093., 3_136.);
                (wave(f) + 0.4 * wave(f * 2.76)) * 0.8 * left.powi(2)
            }
            // A low tone that falls.
            Self::Thump => {
                let f = by(95., 140.);
                let fall = f * t + 3. * (1. - (-t * 90.).xexp());
                (fall * std::f64::consts::TAU).xsin() * 1.4 * left.powi(3)
            }
        }
    }
}

/// How one beat of a bar is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Accent {
    #[default]
    Plain,
    /// The sound of the first beat.
    First,
    /// Louder than others, with their sound.
    Strong,
    Silent,
}
impl Accent {
    pub const ALL: [Self; 4] = [Self::Plain, Self::First, Self::Strong, Self::Silent];
    pub fn letter(self) -> char {
        ['.', '1', '+', '-'][self as usize]
    }
    pub fn name(self) -> &'static str {
        ["Plain", "First", "Strong", "Silent"][self as usize]
    }
}

/// The accents of every meter, two bits for each beat. Nothing is taken from
/// the heap, so the thread that mixes can be given another one at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accents([u64; BEATS]);
impl Default for Accents {
    fn default() -> Self {
        Self([Self::USUAL; BEATS])
    }
}
impl Accents {
    /// The first beat of a bar, and nothing else.
    const USUAL: u64 = Accent::First as u64;
    fn slot(meter: usize) -> usize {
        meter.clamp(1, BEATS) - 1
    }
    pub fn get(&self, meter: usize, beat: usize) -> Accent {
        match beat < BEATS {
            true => Accent::ALL[(self.0[Self::slot(meter)] >> (2 * beat) & 3) as usize],
            false => Accent::Plain,
        }
    }
    pub fn set(&mut self, meter: usize, beat: usize, to: Accent) {
        if beat < meter.min(BEATS) {
            let bar = &mut self.0[Self::slot(meter)];
            *bar = *bar & !(3 << (2 * beat)) | (to as u64) << (2 * beat);
        }
    }
    pub fn usual(&self, meter: usize) -> bool {
        self.0[Self::slot(meter)] == Self::USUAL
    }
    pub fn reset(&mut self, meter: usize) {
        self.0[Self::slot(meter)] = Self::USUAL;
    }
    /// A bar as text, with a letter for each beat.
    pub fn text(&self, meter: usize) -> String {
        (0..meter).map(|b| self.get(meter, b).letter()).collect()
    }
    /// Take over a bar from text. What is missing is plain.
    pub fn read(&mut self, meter: usize, text: &str) -> Result<()> {
        ensure!((1..=BEATS).contains(&meter), "There is no such meter");
        let letters: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
        ensure!(
            letters.len() <= meter,
            "A bar of this meter has {meter} beats",
            meter);
        let mut next = *self;
        next.0[Self::slot(meter)] = 0;
        for (beat, c) in letters.iter().enumerate() {
            let found = Accent::ALL.into_iter().find(|a| a.letter() == *c);
            let found = found.context("Use 1 for the first sound, + strong, . plain and - silent")?;
            next.set(meter, beat, found);
        }
        *self = next;
        Ok(())
    }
}
impl serde::Serialize for Accents {
    /// Only the meters that are not as usual.
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let own = (1..=BEATS).filter(|m| !self.usual(*m));
        to.collect_map(own.map(|m| (m, self.text(m))))
    }
}
impl<'de> serde::Deserialize<'de> for Accents {
    /// What cannot be read is as usual.
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let all = std::collections::BTreeMap::<String, String>::deserialize(from)?;
        let mut accents = Self::default();
        for (meter, text) in all.iter().take(BEATS) {
            if let Ok(meter) = meter.parse() {
                let _ = accents.read(meter, text);
            }
        }
        Ok(accents)
    }
}

/// How the metronome sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Style {
    pub sound: Sound,
    /// Of the first beat. None is the same sound on a higher pitch.
    pub first: Option<Sound>,
    /// In decibels, zero as it always was.
    pub level: i32,
    pub accents: Accents,
}
impl Style {
    pub fn sane(mut self) -> Self {
        self.level = self.level.clamp(LEVELS.0, LEVELS.1);
        self
    }
    /// What `level` stands for. Worked out ahead, once for a change.
    fn gain(&self) -> f64 {
        match self.level {
            0 => 1.,
            n => 10f64.xpowf(f64::from(n) / 20.),
        }
    }
}

pub(super) struct Click {
    pub on: bool,
    rate: Rate,
    style: Style,
    gain: f64,
    sections: Arc<[session::Section]>,
    lap: Option<session::launcher::Lap>,
}
impl Click {
    pub fn new(s: &Session, cycle: bool) -> Self {
        let (from, to) = s.cycle_range();
        Self {
            on: false,
            rate: s.rate,
            style: Style::default(),
            gain: 1.,
            sections: s.sections().into(),
            lap: (cycle && from < to).then_some(session::launcher::Lap { from, to }),
        }
    }
    pub fn dress(&mut self, style: Style) {
        (self.style, self.gain) = (style, style.gain());
    }
    /// Frames since the last beat of the meter, where the ruler has it, and
    /// how that beat is played.
    fn beat(&self, frame: u64) -> (u64, Accent) {
        let s = tempo::at(&self.sections, frame);
        let (_, beat, since) = s.count(frame);
        let accents = &self.style.accents;
        (since, accents.get(s.meter as usize, beat as usize))
    }
    /// The beats before frame `start`, with `left` frames to go. Always heard.
    pub fn count(&self, start: u64, left: u64, out: &mut [Frame]) -> usize {
        let n = (out.len() as u64).min(left) as usize;
        let frame = self.lap.map_or(start, |lap| lap.timeline(start));
        // At the tempo and in the meter that it leads up to.
        let s = tempo::at(&self.sections, frame);
        let length = self.rate.f64() * 60. / s.speed(frame as f64) * s.unit();
        for (i, y) in out[..n].iter_mut().enumerate() {
            let left = left - i as u64;
            // Whole beats to go, and the frames since the last of them.
            let beats = (left as f64 / length - 1e-9).ceil();
            let since = ((beats * length).round() as u64).saturating_sub(left);
            let meter = s.meter.max(1) as u64;
            let beat = (meter - beats as u64 % meter) % meter;
            // Nobody can come in on a beat that is not there.
            let accent = match self.style.accents.get(meter as usize, beat as usize) {
                Accent::Silent => Accent::Plain,
                accent => accent,
            };
            *y = [self.sound(since, accent); 2];
        }
        n
    }
    fn sound(&self, since: u64, accent: Accent) -> f32 {
        let style = &self.style;
        let (sound, high, level) = match accent {
            _ if since >= length(self.rate) => return 0.,
            Accent::Silent => return 0.,
            // Another sound is told by itself, and needs no other pitch.
            Accent::First => match style.first {
                Some(first) => (first, first == style.sound, 0.35),
                None => (style.sound, true, 0.35),
            },
            Accent::Strong => (style.sound, false, 0.35),
            Accent::Plain => (style.sound, false, 0.22),
        };
        (sound.at(since, high, self.rate) * level * self.gain) as f32
    }
    /// `at` is the performance frame of the first one.
    pub fn add(&self, at: u64, out: &mut [Frame]) {
        if !self.on {
            return;
        }
        // Where the last click began, for as long as nothing else can come.
        let (mut since, mut accent, mut until) = (0, Accent::Plain, 0);
        for (i, y) in out.iter_mut().enumerate() {
            let at = at + i as u64;
            if at >= until {
                let frame = self.lap.map_or(at, |lap| lap.timeline(at));
                (since, accent) = self.beat(frame);
                let next = tempo::next_line(&self.sections, frame, session::Section::unit);
                let end = self.lap.map_or(next, |lap| match frame < lap.to {
                    true => next.min(lap.to),
                    false => next,
                });
                until = at + (end - frame);
            } else {
                since += 1;
            }
            let x = self.sound(since, accent);
            y[0] += x;
            y[1] += x;
        }
    }
}

/// Write the beats of a part of the song to a file of their own, as they are
/// heard beside it.
pub fn render(
    s: &Session,
    path: &Path,
    spec: mastering::Spec,
    (from, to): (u64, u64),
    style: Style,
    progress: &mastering::Progress,
) -> Result<mastering::Report> {
    ensure!(from < to && to <= s.rate.most(), "Choose a range inside the song");
    let s = &*s.at_own();
    let (from, to) = (s.rate.long(from), s.rate.long(to));
    let mut click = Click::new(s, false);
    click.dress(style);
    click.on = true;
    mastering::write(path, spec, (to - from, s.rate), progress, |out| {
        let mut at = from;
        while at < to {
            let mut buf = [[0.; 2]; BLOCK];
            let n = (to - at).min(BLOCK as u64) as usize;
            click.add(at, &mut buf[..n]);
            out(buf[..n].as_flattened())?;
            progress.step(mastering::Stage::Render, at - from, to - from)?;
            at += n as u64;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_fall_on_the_beats_of_every_section_and_lap() {
        let mut s = Session::default();
        s.timing(session::Marker {
            frame: 60_000,
            bpm: 90.into(),
            meter: 3,
        })
        .unwrap();
        let mut c = Click::new(&s, false);
        let mut out = vec![[0f32; 2]; 260_000];
        c.add(0, &mut out);
        assert!(out.iter().all(|y| *y == [0.; 2]), "off at first");
        c.on = true;
        // In uneven blocks, which must not matter.
        let mut at = 0;
        for n in [7usize, 256, 1000].iter().cycle() {
            let end = (at + n).min(out.len());
            let first = at as u64;
            c.add(first, &mut out[at..end]);
            at = end;
            if at == out.len() {
                break;
            }
        }
        // Loud right after a beat and silent before the next one.
        let loud = |f: usize| out[f..f + 400].iter().fold(0f32, |m, y| m.max(y[0]));
        let mut beats = vec![0usize, 24_000, 48_000];
        beats.extend((0..6).map(|n| 60_000 + n * 32_000));
        for (i, &b) in beats.iter().enumerate() {
            let bar = b == 0 || b >= 60_000 && (b - 60_000).is_multiple_of(96_000);
            let level = loud(b);
            assert!((level > 0.3) == bar && level > 0.15, "beat {i}: {level}");
            let next = beats.get(i + 1).copied().unwrap_or(b + 20_000);
            assert_eq!(loud(next - 401), 0., "beat {i}");
        }
        // Round a loop it starts over with the loop.
        let mut c = Click::new(&s, false);
        c.lap = Some(session::launcher::Lap {
            from: 24_000,
            to: 48_000,
        });
        c.on = true;
        let mut out = vec![[0f32; 2]; 400];
        c.add(72_000, &mut out);
        assert!(out.iter().any(|y| y[0] > 0.1));
    }

    /// Frames of the first sound.
    const LEN: u64 = RATE as u64 / 25;

    /// The first sound as it was before there were others.
    fn before(since: u64, first: bool) -> f32 {
        if since >= LEN {
            return 0.;
        }
        let t = since as f64 / RATE as f64;
        let hertz = if first { HIGH } else { LOW };
        let fade = (1. - since as f64 / LEN as f64).powi(2);
        let level = if first { 0.35 } else { 0.22 };
        ((t * hertz * std::f64::consts::TAU).xsin() * fade * level) as f32
    }

    #[test]
    fn a_metronome_that_nobody_changed_is_the_same_to_the_bit() {
        let c = Click::new(&Session::default(), false);
        for n in 0..LEN + 10 {
            assert_eq!(c.sound(n, Accent::First).to_bits(), before(n, true).to_bits());
            assert_eq!(c.sound(n, Accent::Plain).to_bits(), before(n, false).to_bits());
        }
        let text = serde_json::to_string(&Style::default()).unwrap();
        assert_eq!(text, r#"{"sound":"beep","first":null,"level":0,"accents":{}}"#);
    }

    #[test]
    fn every_sound_is_heard_begins_softly_enough_and_ends_at_nothing() {
        for sound in Sound::ALL {
            for high in [false, true] {
                let all: Vec<f64> = (0..LEN + 100).map(|n| sound.at(n, high, Rate::FILE)).collect();
                let peak = all.iter().fold(0f64, |m, x| m.max(x.abs()));
                let what = format!("{} {high}: {peak}", sound.name());
                assert!((0.4..1.7).contains(&peak), "{what}");
                assert!(all[LEN as usize..].iter().all(|x| *x == 0.), "{what}");
                // It fades instead of being cut off.
                assert!(all[LEN as usize - 1].abs() < 1e-3, "{what}");
            }
            // The two pitches can be told apart.
            let differs = |n| sound.at(n, true, Rate::FILE) != sound.at(n, false, Rate::FILE);
            assert!((1..200).filter(|n| differs(*n)).count() > 150);
        }
    }

    #[test]
    fn accents_fall_on_their_beats_to_the_sample() -> Result<()> {
        // Seven in a bar: three and two and two, then three with a silent one.
        let mut s = Session {
            meter: 7,
            ..Session::default()
        };
        s.timing(session::Marker {
            frame: 14 * 24_000,
            bpm: 120.into(),
            meter: 3,
        })?;
        let mut style = Style {
            sound: Sound::Wood,
            first: Some(Sound::Ping),
            level: -6,
            ..Style::default()
        };
        style.accents.read(7, "1..+.+.")?;
        style.accents.read(3, "1-.")?;
        let mut c = Click::new(&s, false);
        c.dress(style);
        c.on = true;
        let mut out = vec![[0f32; 2]; 20 * 24_000];
        for (i, part) in out.chunks_mut(BLOCK + 3).enumerate() {
            c.add((i * (BLOCK + 3)) as u64, part);
        }
        let bar = "1..+.+.".repeat(2) + &"1-.".repeat(2);
        let gain = 10f64.xpowf(-6. / 20.);
        for (beat, letter) in bar.chars().enumerate() {
            for n in 0..24_000 {
                let want = match letter {
                    '1' => Sound::Ping.at(n, false, Rate::FILE) * 0.35 * gain,
                    '+' => Sound::Wood.at(n, false, Rate::FILE) * 0.35 * gain,
                    '.' => Sound::Wood.at(n, false, Rate::FILE) * 0.22 * gain,
                    _ => 0.,
                } as f32;
                let got = out[beat * 24_000 + n as usize];
                assert_eq!(got, [want; 2], "beat {beat}, frame {n}");
            }
        }
        // The count-in has the same bar behind it, and leaves no beat out.
        let mut lead = vec![[0f32; 2]; 3 * 24_000];
        assert_eq!(c.count(14 * 24_000, 3 * 24_000, &mut lead), 3 * 24_000);
        for (beat, sound, level) in [(0, Sound::Ping, 0.35), (1, Sound::Wood, 0.22)] {
            let want = (sound.at(100, false, Rate::FILE) * level * gain) as f32;
            assert_eq!(lead[beat * 24_000 + 100], [want; 2]);
        }
        Ok(())
    }

    #[test]
    fn a_file_of_the_beats_is_what_is_heard() -> Result<()> {
        let s = Session::default();
        let mut style = Style {
            sound: Sound::Stick,
            level: 3,
            ..Style::default()
        };
        style.accents.read(4, "1.+-")?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("click.wav");
        let spec = mastering::Spec {
            bits: 32,
            dither: mastering::Dither::Off,
            ..mastering::Spec::default()
        };
        let part = (12_345, 200_000);
        let report = render(&s, &path, spec, part, style, &Default::default())?;
        assert_eq!(report.frames, part.1 - part.0);
        let mut c = Click::new(&s, false);
        c.dress(style);
        c.on = true;
        let mut want = vec![[0f32; 2]; (part.1 - part.0) as usize];
        c.add(part.0, &mut want);
        let mut file = hound::WavReader::open(&path)?;
        let got: Vec<f32> = file.samples::<f32>().collect::<Result<_, _>>()?;
        assert!(got == want.as_flattened(), "the file differs");
        assert!(got.iter().any(|x| x.abs() > 0.3));
        Ok(())
    }

    #[test]
    fn accents_are_kept_as_text_and_nonsense_is_left_out() -> Result<()> {
        let mut a = Accents::default();
        assert_eq!((a.text(4), a.usual(4)), ("1...".into(), true));
        a.read(5, "1.+")?;
        assert_eq!(a.text(5), "1.+..");
        assert!(a.read(3, "1...").is_err() && a.read(3, "x").is_err());
        assert!(a.read(0, "").is_err() && a.read(33, "").is_err());
        assert_eq!(a.text(3), "1..");
        a.set(32, 31, Accent::Strong);
        a.set(4, 4, Accent::Strong);
        assert!(a.usual(4) && a.get(32, 31) == Accent::Strong);
        let text = serde_json::to_string(&a)?;
        assert!(text.starts_with(r#"{"5":"1.+..","32":"1..."#), "{text}");
        assert_eq!(serde_json::from_str::<Accents>(&text)?, a);
        let odd = r#"{"5":"1.+..","99":"1","x":"1","4":"what"}"#;
        a.reset(32);
        assert_eq!(serde_json::from_str::<Accents>(odd)?, a);
        Ok(())
    }
}
