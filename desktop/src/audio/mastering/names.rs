// SPDX-License-Identifier: GPL-3.0-or-later
//! Names of exported files, made from a text with fields in it, such as
//! `{project} - {marker} {take}`. What a field has nothing to say about is
//! left out, together with the dash or space beside it.
use super::Spec;
use anyhow::{ensure, Result};
use std::{collections::HashMap, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Project,
    Track,
    /// What a track is a part of: the outermost folder that it lies in.
    Stem,
    Marker,
    /// Of a track as the mixer counts, or of a stretch.
    Number,
    Date,
    /// The first number that no file in the folder has yet.
    Take,
    Depth,
    Rate,
}
impl Field {
    pub const ALL: [Self; 9] = [
        Self::Project,
        Self::Track,
        Self::Stem,
        Self::Marker,
        Self::Number,
        Self::Date,
        Self::Take,
        Self::Depth,
        Self::Rate,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Track => "track",
            Self::Stem => "stem",
            Self::Marker => "marker",
            Self::Number => "number",
            Self::Date => "date",
            Self::Take => "take",
            Self::Depth => "depth",
            Self::Rate => "rate",
        }
    }
}
/// What the fields say for one file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub project: String,
    pub track: String,
    pub stem: String,
    pub marker: String,
    pub number: String,
    /// As in 2026-01-31.
    pub date: String,
    /// A file without audio, which has no depth and no rate.
    pub silent: bool,
}
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Text(String),
    Field(Field),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Scheme(Vec<Part>);
/// For several files at once, where the user gave no scheme. Songs have more
/// than one verse, so the names count.
pub const USUAL: &str = "{project} {take} - {number} {marker}";
/// The longest name in characters, without the ending, and in bytes, which is
/// what disks count.
const LONGEST: usize = 120;
const BYTES: usize = 240;
/// The same for one field, so that what follows it is not cut off.
const FIELD: (usize, usize) = (50, 100);
const MOST: u32 = 9999;

/// A name that every common file system can hold, or nothing.
fn clean(text: &str, (most, bytes): (usize, usize)) -> String {
    let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    let text: String = text.chars().map(|c| if bad(c) { '_' } else { c }).collect();
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut size = 0;
    let fits = |c: &char| {
        size += c.len_utf8();
        size <= bytes
    };
    let text: String = text.chars().take(most).take_while(fits).collect();
    // One dot in front hides a file, and one at the end is lost elsewhere.
    text.trim_matches(|c: char| c == '.' || c.is_whitespace())
        .into()
}
impl Scheme {
    pub fn read(text: &str) -> Result<Self> {
        let mut parts = vec![];
        let mut rest = text.trim();
        while !rest.is_empty() {
            let Some(at) = rest.find('{') else {
                parts.push(Part::Text(rest.into()));
                break;
            };
            if at > 0 {
                parts.push(Part::Text(rest[..at].into()));
            }
            let end = rest[at..].find('}').map(|n| at + n);
            let word = end.map_or("", |end| rest[at + 1..end].trim());
            let field = Field::ALL
                .into_iter()
                .find(|f| f.name().eq_ignore_ascii_case(word));
            ensure!(
                field.is_some(),
                "Fields are {}",
                Field::ALL.map(|f| format!("{{{}}}", f.name())).join(" ")
            );
            parts.extend(field.map(Part::Field));
            rest = &rest[end.map_or(rest.len(), |e| e + 1)..];
        }
        ensure!(!parts.is_empty(), "Type a name, or some of the fields");
        Ok(Self(parts))
    }
    pub fn has(&self, f: Field) -> bool {
        self.0.contains(&Part::Field(f))
    }
    /// The name of a file without its ending.
    pub fn name(&self, f: &Facts, spec: &Spec, take: u32) -> String {
        let name = clean(&self.raw(f, spec, take), (LONGEST, BYTES));
        match name.is_empty() {
            true => "Untitled".into(),
            false => name,
        }
    }
    /// Whether that name leaves something out, or says it with other signs,
    /// because a disk would not take it.
    pub fn mends(&self, f: &Facts, spec: &Spec) -> bool {
        let other = |text: &str, most| {
            let plain: Vec<&str> = text.split_whitespace().collect();
            clean(text, most) != plain.join(" ")
        };
        let said = |p: &Part| match p {
            Part::Field(Field::Project) => other(&f.project, FIELD),
            Part::Field(Field::Track) => other(&f.track, FIELD),
            Part::Field(Field::Stem) => other(&f.stem, FIELD),
            Part::Field(Field::Marker) => other(&f.marker, FIELD),
            _ => false,
        };
        self.0.iter().any(said) || other(&self.raw(f, spec, 1), (LONGEST, BYTES))
    }
    fn raw(&self, f: &Facts, spec: &Spec, take: u32) -> String {
        let say = |field: Field| match field {
            Field::Project => clean(&f.project, FIELD),
            Field::Track => clean(&f.track, FIELD),
            Field::Stem => clean(&f.stem, FIELD),
            Field::Marker => clean(&f.marker, FIELD),
            Field::Number => clean(&f.number, FIELD),
            Field::Date => clean(&f.date, FIELD),
            Field::Take => format!("{take:02}"),
            Field::Depth | Field::Rate if f.silent => String::new(),
            Field::Depth if spec.format.lossy() => spec.format.quality_name(spec.quality),
            Field::Depth => spec.depth_name(),
            Field::Rate => format!("{} kHz", f64::from(spec.rate) / 1000.),
        };
        // Text without a letter only keeps its neighbours apart.
        let joint = |t: &str| !t.chars().any(char::is_alphanumeric);
        let mut out = String::new();
        // Since the last word: what stands between it and the next one.
        let mut between: Option<&str> = None;
        for p in &self.0 {
            let word = match p {
                Part::Text(t) if joint(t) => {
                    between = between.or(Some(t));
                    continue;
                }
                Part::Text(t) => t.clone(),
                Part::Field(field) => say(*field),
            };
            if word.is_empty() {
                continue;
            }
            if let Some(t) = between.take() {
                let open = t.contains(['(', '[']);
                if !out.is_empty() || open {
                    out += t;
                }
            }
            out += &word;
        }
        // Whatever closes a bracket at the end.
        if let Some(t) = between.filter(|t| t.contains([')', ']'])) {
            out += t.trim_end();
        }
        out
    }
}
/// Why a name cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    /// Another file of this export would have it too.
    Twice,
    /// There is a file or folder of this name.
    There,
}
impl Clash {
    pub fn why(self) -> &'static str {
        match self {
            Self::Twice => "the same name twice",
            Self::There => "there already",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    /// With its ending.
    pub file: String,
    pub clash: Option<Clash>,
    /// The disk would not take all that it should say.
    pub mended: bool,
}
/// The names for files with these facts in a folder. A take is the first one
/// that is free for all of them, so files made together share a number.
pub fn plan(scheme: &Scheme, all: &[Facts], spec: &Spec, ending: &str, dir: &Path) -> Vec<Planned> {
    let names = |take: u32| -> Vec<String> {
        let one = |f: &Facts| format!("{}.{ending}", scheme.name(f, spec, take));
        all.iter().map(one).collect()
    };
    let there = |n: &String| dir.join(n).symlink_metadata().is_ok();
    let mut files = names(1);
    if scheme.has(Field::Take) {
        let mut take = 1;
        while take < MOST && files.iter().any(there) {
            take += 1;
            files = names(take);
        }
    }
    let mut count: HashMap<String, usize> = HashMap::new();
    for n in &files {
        // Not every file system tells capitals from small letters.
        *count.entry(n.to_lowercase()).or_default() += 1;
    }
    let clash = |n: &String| match (count[&n.to_lowercase()] > 1, there(n)) {
        (true, _) => Some(Clash::Twice),
        (_, true) => Some(Clash::There),
        _ => None,
    };
    files
        .iter()
        .zip(all)
        .map(|(n, f)| Planned {
            file: n.clone(),
            clash: clash(n),
            mended: scheme.mends(f, spec),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{super::Format, *};

    fn facts() -> Facts {
        Facts {
            project: "Evening".into(),
            track: "Low: end".into(),
            stem: "Bass".into(),
            marker: "Verse 1".into(),
            number: "07".into(),
            date: "2026-01-31".into(),
            silent: false,
        }
    }
    fn name(text: &str, f: &Facts) -> String {
        let spec = Spec {
            bits: 24,
            ..Spec::default()
        };
        Scheme::read(text).unwrap().name(f, &spec, 3)
    }

    #[test]
    fn every_field_says_its_part() {
        let f = facts();
        for (text, want) in [
            ("{project}", "Evening"),
            ("{project} - {track}", "Evening - Low_ end"),
            ("{stem}/{track}", "Bass_Low_ end"),
            ("{Marker} {take}", "Verse 1 03"),
            ("{number} {track}", "07 Low_ end"),
            ("{date} {project}", "2026-01-31 Evening"),
            ("{project} ({depth}, {rate})", "Evening (24-bit, 48 kHz)"),
            ("Mix of {project} take {take}", "Mix of Evening take 03"),
            ("  just a name  ", "just a name"),
            ("..{project}..", "Evening"),
        ] {
            assert_eq!(name(text, &f), want, "{text}");
        }
        let lossy = Spec {
            format: Format::Opus,
            quality: super::super::Quality::Kbps(160),
            ..Spec::default()
        };
        let s = Scheme::read("{depth}").unwrap();
        assert_eq!(s.name(&f, &lossy, 1), "160 kbps");
    }
    #[test]
    fn what_is_empty_takes_its_dash_along() {
        let none = Facts {
            track: String::new(),
            marker: " ".into(),
            stem: String::new(),
            ..facts()
        };
        for (text, want) in [
            ("{project} - {track} - {take}", "Evening - 03"),
            ("{track} - {project}", "Evening"),
            ("{project} - {track}", "Evening"),
            ("{project}_{stem}_{track}_{marker}", "Evening"),
            ("{track}{marker}", "Untitled"),
            ("{marker} - {track} - {date}", "2026-01-31"),
        ] {
            assert_eq!(name(text, &none), want, "{text}");
        }
        // Every pair of fields with nothing to say about one of them.
        for a in Field::ALL {
            for b in Field::ALL {
                let text = format!("{{{}}} - {{{}}}", a.name(), b.name());
                let n = name(&text, &none);
                assert!(
                    !n.starts_with('-') && !n.ends_with('-') && !n.contains("- -"),
                    "{text}: {n}"
                );
            }
        }
    }
    #[test]
    fn names_hold_on_any_disk() {
        let f = Facts {
            project: format!("../../etc/\u{7}{}", "x".repeat(400)),
            ..facts()
        };
        let n = name("{project}", &f);
        assert!(!n.contains('/') && !n.starts_with('.') && n.chars().count() <= LONGEST);
        // Letters of more than one byte, with the take still behind them.
        let f = Facts {
            project: "音".repeat(300),
            marker: "é".repeat(300),
            ..facts()
        };
        let n = name("{project} - {marker} {take}", &f);
        assert!(n.len() <= BYTES && n.ends_with(" 03"), "{n}");
        for bad in ["{what}", "{project", "", "   ", "{}"] {
            let e = Scheme::read(bad).unwrap_err().to_string();
            assert!(e.contains("fields") || e.contains("{take}"), "{e}");
        }
    }
    #[test]
    fn what_a_disk_does_not_take_is_mended_and_said() {
        let spec = Spec::default();
        let says = |text: &str, f: &Facts| Scheme::read(text).unwrap().mends(f, &spec);
        // The track has a colon, which matters where it is named.
        let odd = |project: &str| Facts {
            project: project.into(),
            ..facts()
        };
        assert!(says("{project} {track}", &facts()));
        assert!(!says("{project} {marker} {take} ({depth}, {rate})", &facts()));
        assert!(says("{project}/{marker}", &facts()) && says("{project}..", &odd("a?")));
        for text in ["a/b", "a\u{7}b", ".hidden", "x?"] {
            assert!(says("{project}", &odd(text)), "{text}");
        }
        assert!(says("{project}", &odd(&"x".repeat(51))));
        // Spaces more or less are nothing to talk about.
        assert!(!says("{project}", &odd("  two   words ")));
        // A file without audio has no depth and no rate.
        let f = Facts {
            silent: true,
            ..facts()
        };
        assert_eq!(name("{project} ({depth}, {rate})", &f), "Evening");
        assert_eq!(name("{project} {rate} {take}", &f), "Evening 03");
    }
    #[test]
    fn clashes_are_found_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let all: Vec<Facts> = ["Verse", "verse", "Bridge"]
            .map(|m| Facts {
                marker: m.into(),
                ..facts()
            })
            .to_vec();
        let spec = Spec::default();
        let plan = |text: &str| plan(&Scheme::read(text).unwrap(), &all, &spec, "wav", dir.path());
        let clashes = |p: Vec<Planned>| p.iter().map(|p| p.clash).collect::<Vec<_>>();
        let twice = Some(Clash::Twice);
        assert_eq!(clashes(plan("{project}")), [twice; 3]);
        assert_eq!(clashes(plan("{marker}")), [twice, twice, None]);
        std::fs::write(dir.path().join("Bridge.wav"), b"").unwrap();
        assert_eq!(clashes(plan("{marker}"))[2], Some(Clash::There));
        // One number for all of them, which is free for each.
        std::fs::write(dir.path().join("Bridge 01.wav"), b"").unwrap();
        let p = plan("{marker} {take}");
        assert_eq!((p[2].file.as_str(), p[2].clash), ("Bridge 02.wav", None));
        assert_eq!(p[0].file, "Verse 02.wav");
        // A link that leads nowhere is a name that is taken as well.
        let link = dir.path().join("Bridge 02.wav");
        std::os::unix::fs::symlink("/path/to/nowhere", link).unwrap();
        assert_eq!(plan("{marker} {take}")[2].file, "Bridge 03.wav");
    }
}
