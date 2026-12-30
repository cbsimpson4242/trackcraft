// SPDX-License-Identifier: GPL-3.0-or-later
//! What a finished file says about itself: title, artist, album, year, comment,
//! tempo and key, in the way that each format has for it.
//!
//! WAV has a list of texts for the first five, and like AIFF it can carry the
//! block that MP3 files begin with, which has all of them. FLAC, Ogg and Opus
//! have lines of text. An MP4 file has no place for a key, and holds the
//! tempo as a whole number.
use super::Format;
use crate::session::{tempo, Session};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: String,
    pub comment: String,
    /// Beats a minute. Zero for none.
    pub tempo: f64,
    /// As in `F#m`.
    pub key: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Title,
    Artist,
    Album,
    Year,
    Comment,
    Tempo,
    Key,
}
impl Tag {
    pub const ALL: [Self; 7] = [
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Year,
        Self::Comment,
        Self::Tempo,
        Self::Key,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::Year => "year",
            Self::Comment => "comment",
            Self::Tempo => "tempo",
            Self::Key => "key",
        }
    }
}
/// The tags that files of a format can hold.
pub fn takes(format: Format) -> &'static [Tag] {
    match format {
        Format::Aac | Format::Alac => &Tag::ALL[..6],
        _ => &Tag::ALL,
    }
}
fn number(tempo: f64) -> String {
    format!("{}", (tempo * 100.).round() / 100.)
}
/// Which of the two that the music itself tells are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told {
    pub tempo: bool,
    pub key: bool,
}
impl Tags {
    /// What a project says about itself, for a file with this stretch of it.
    /// The name of the project stands in for a title that is not given, but
    /// where nothing was filled in, nothing is written. A tempo or key that
    /// changes on the way says nothing about the whole, so it is left out.
    pub fn of(s: &Session, name: &str, (from, to): (u64, u64), told: Told) -> Self {
        let i = &s.info;
        let mut new = Self {
            title: i.title.trim().into(),
            artist: i.author.trim().into(),
            album: i.album.trim().into(),
            year: i.year.trim().into(),
            comment: i.comments.trim().into(),
            ..Self::default()
        };
        if new.is_empty() {
            return new;
        }
        if new.title.is_empty() {
            new.title = name.trim().into();
        }
        let last = to.saturating_sub(1).max(from);
        if told.tempo {
            let map = s.sections();
            let bpm = tempo::at(&map, from).bpm;
            let mut inside = map.iter().filter(|x| x.frame < to && x.end > from);
            if inside.all(|x| x.steady() && x.bpm == bpm) {
                new.tempo = bpm.f64();
            }
        }
        if told.key {
            let changes = s.tonal.next(from).is_some_and(|at| at <= last);
            if let Some(k) = s.tonal.at(from).filter(|k| k.scale < 4 && !changes) {
                // The first four scales are major and the kinds of minor.
                let minor = if k.minor() { "m" } else { "" };
                new.key = format!("{}{minor}", k.letter(k.root.into()));
            }
        }
        new
    }
    /// The same for a file that holds a part: a stem, or what a marker begins.
    pub fn titled(&self, part: &str) -> Self {
        let mut new = self.clone();
        if !self.is_empty() && !part.trim().is_empty() {
            new.title = match self.title.is_empty() {
                true => part.trim().into(),
                false => format!("{} - {}", self.title, part.trim()),
            };
        }
        new
    }
    pub fn is_empty(&self) -> bool {
        self.all().next().is_none()
    }
    fn say(&self, t: Tag) -> String {
        let text = match t {
            Tag::Title => &self.title,
            Tag::Artist => &self.artist,
            Tag::Album => &self.album,
            Tag::Year => &self.year,
            Tag::Comment => &self.comment,
            Tag::Key => &self.key,
            Tag::Tempo if self.tempo > 0. => return number(self.tempo),
            Tag::Tempo => return String::new(),
        };
        text.trim().replace('\0', "")
    }
    /// Those that say something.
    fn all(&self) -> impl Iterator<Item = (Tag, String)> + '_ {
        let all = Tag::ALL.into_iter().map(|t| (t, self.say(t)));
        all.filter(|t| !t.1.is_empty())
    }
    /// What an encoder program is told, for the container that it writes.
    pub fn options(&self, format: Format) -> Vec<String> {
        let mut out = vec![];
        for (tag, text) in self.all().filter(|t| takes(format).contains(&t.0)) {
            let name = match (format, tag) {
                (_, Tag::Title | Tag::Artist | Tag::Album | Tag::Comment) => tag.name(),
                (_, Tag::Year) => "date",
                (Format::Mp3, Tag::Tempo) => "TBPM",
                (Format::Mp3, Tag::Key) => "TKEY",
                (Format::Aac | Format::Alac, Tag::Tempo) => {
                    let whole = self.tempo.round().clamp(1., 65_535.);
                    out.extend(["-metadata".into(), format!("tmpo={whole}")]);
                    continue;
                }
                (_, Tag::Tempo) => "BPM",
                (_, Tag::Key) => "KEY",
            };
            out.extend(["-metadata".into(), format!("{name}={text}")]);
        }
        out
    }
    /// The lines of FLAC and Ogg files, behind the name of the program.
    pub fn comments(&self) -> Vec<u8> {
        let lines: Vec<String> = self
            .all()
            .map(|(tag, text)| {
                let name = match tag {
                    Tag::Year => "DATE".into(),
                    Tag::Tempo => "BPM".into(),
                    t => t.name().to_uppercase(),
                };
                format!("{name}={text}")
            })
            .collect();
        let mut out = vec![];
        let mut put = |text: &[u8]| {
            out.extend((text.len() as u32).to_le_bytes());
            out.extend(text);
        };
        put(b"TrackCraft");
        let mut all = vec![];
        for l in &lines {
            all.extend((l.len() as u32).to_le_bytes());
            all.extend(l.as_bytes());
        }
        out.extend((lines.len() as u32).to_le_bytes());
        out.extend(all);
        out
    }
    /// The block at the start of MP3 files, version 2.3, which WAV and AIFF
    /// files can have as well.
    pub fn block(&self) -> Vec<u8> {
        let wide = |text: &str| -> Vec<u8> {
            let units = std::iter::once(0xfeff).chain(text.encode_utf16());
            units.flat_map(u16::to_le_bytes).collect()
        };
        let mut frames = vec![];
        for (tag, text) in self.all() {
            let (name, body) = match tag {
                Tag::Comment => {
                    // A language, and an empty description before the text.
                    let body = [b"\x01und".to_vec(), wide(""), vec![0; 2], wide(&text)];
                    (b"COMM", body.concat())
                }
                tag => {
                    let name = match tag {
                        Tag::Title => b"TIT2",
                        Tag::Artist => b"TPE1",
                        Tag::Album => b"TALB",
                        Tag::Year => b"TYER",
                        Tag::Tempo => b"TBPM",
                        _ => b"TKEY",
                    };
                    (name, [vec![1], wide(&text)].concat())
                }
            };
            frames.extend(name);
            frames.extend((body.len() as u32).to_be_bytes());
            frames.extend([0, 0]);
            frames.extend(body);
        }
        let n = frames.len() as u32;
        let mut out = b"ID3\x03\0\0".to_vec();
        // Seven bits of its size in each byte.
        out.extend([21, 14, 7, 0].map(|s| (n >> s & 0x7f) as u8));
        out.extend(frames);
        out
    }
    /// The chunks of a WAV file, to follow its audio.
    pub fn wav(&self) -> Vec<u8> {
        if self.is_empty() {
            return vec![];
        }
        let mut list = b"INFO".to_vec();
        for (tag, text) in self.all() {
            let name = match tag {
                Tag::Title => b"INAM",
                Tag::Artist => b"IART",
                Tag::Album => b"IPRD",
                Tag::Year => b"ICRD",
                Tag::Comment => b"ICMT",
                Tag::Tempo | Tag::Key => continue,
            };
            chunk(&mut list, name, &[text.as_bytes(), b"\0"].concat(), false);
        }
        let mut out = vec![];
        if list.len() > 4 {
            chunk(&mut out, b"LIST", &list, false);
        }
        chunk(&mut out, b"id3 ", &self.block(), false);
        out
    }
    /// The same for AIFF and AIFF-C.
    pub fn aiff(&self) -> Vec<u8> {
        if self.is_empty() {
            return vec![];
        }
        let mut out = vec![];
        for (tag, text) in self.all() {
            let name = match tag {
                Tag::Title => b"NAME",
                Tag::Artist => b"AUTH",
                Tag::Comment => b"ANNO",
                _ => continue,
            };
            chunk(&mut out, name, text.as_bytes(), true);
        }
        chunk(&mut out, b"ID3 ", &self.block(), true);
        out
    }
}
/// A named piece of a file. The next one begins at an even place.
fn chunk(out: &mut Vec<u8>, name: &[u8; 4], body: &[u8], big: bool) {
    let n = body.len() as u32;
    out.extend(name);
    out.extend(if big {
        n.to_be_bytes()
    } else {
        n.to_le_bytes()
    });
    out.extend(body);
    if !body.len().is_multiple_of(2) {
        out.push(0);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::collections::BTreeMap;

    pub fn all() -> Tags {
        Tags {
            title: "Evening = song".into(),
            artist: "Ärla & Co".into(),
            album: "Third".into(),
            year: "2026".into(),
            comment: "Two lines\nof it".into(),
            tempo: 97.5,
            key: "F#m".into(),
        }
    }
    /// The block, read by the letter of its format.
    pub fn frames(raw: &[u8]) -> BTreeMap<String, String> {
        assert_eq!(&raw[..5], b"ID3\x03\0");
        let size = raw[6..10].iter().fold(0, |n, b| n << 7 | usize::from(*b));
        assert_eq!(size + 10, raw.len());
        let text = |b: &[u8]| -> String {
            let units: Vec<u16> = b
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            assert_eq!(units[0], 0xfeff);
            String::from_utf16(&units[1..]).unwrap()
        };
        let (mut at, mut out) = (10, BTreeMap::new());
        while at < raw.len() {
            let name = String::from_utf8(raw[at..at + 4].to_vec()).unwrap();
            let len = u32::from_be_bytes(raw[at + 4..at + 8].try_into().unwrap()) as usize;
            let body = &raw[at + 10..at + 10 + len];
            assert_eq!(body[0], 1);
            let from = if name == "COMM" { 8 } else { 1 };
            out.insert(name, text(&body[from..]));
            at += 10 + len;
        }
        out
    }
    pub fn check(found: &BTreeMap<String, String>, names: [&str; 7]) {
        let want = [
            "Evening = song",
            "Ärla & Co",
            "Third",
            "2026",
            "Two lines\nof it",
            "97.5",
            "F#m",
        ];
        for (name, want) in names.into_iter().zip(want) {
            assert_eq!(found.get(name).map(String::as_str), Some(want), "{name}");
        }
    }

    #[test]
    fn the_block_holds_everything() {
        let found = frames(&all().block());
        check(
            &found,
            ["TIT2", "TPE1", "TALB", "TYER", "COMM", "TBPM", "TKEY"],
        );
        assert!(Tags::default().is_empty() && Tags::default().wav().is_empty());
        assert!(Tags::default().aiff().is_empty());
    }
    #[test]
    fn encoders_are_told_in_their_own_words() {
        let tags = all();
        let told = |f| tags.options(f).join("|");
        let mp3 = told(Format::Mp3);
        assert!(mp3.starts_with("-metadata|title=Evening = song|-metadata|artist="));
        assert!(mp3.contains("|TBPM=97.5|") && mp3.ends_with("|TKEY=F#m"));
        assert!(told(Format::Opus).contains("|BPM=97.5|-metadata|KEY=F#m"));
        let mp4 = told(Format::Alac);
        assert!(mp4.ends_with("|tmpo=98") && !mp4.contains("F#m"));
        assert!(Tags::default().options(Format::Mp3).is_empty());
    }
}
