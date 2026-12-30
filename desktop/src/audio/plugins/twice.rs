// SPDX-License-Identifier: GPL-3.0-or-later
//! Plugins that are installed in two formats, and which of the two is offered.
//!
//! Nothing says that two files hold the same plugin, so it is one if its name,
//! its maker and its kind are the same. Only the list for choosing a new one
//! leaves the other out: a project keeps what it has, in the format it has it.
use super::{census::Found, *};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Prefer {
    /// Neither: both are offered.
    #[default]
    Both,
    Clap,
    Vst3,
}
impl Prefer {
    pub const ALL: [Self; 3] = [Self::Both, Self::Clap, Self::Vst3];
    #[allow(dead_code)] // Only one of the editors has a page for it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Both => "Show both",
            Self::Clap => "Only CLAP",
            Self::Vst3 => "Only VST3",
        }
    }
    /// The one after, the first again behind the last.
    pub fn next(self) -> Self {
        let at = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }
    /// The format that goes first, by the ending of its files.
    fn ending(self) -> Option<&'static str> {
        match self {
            Self::Both => None,
            Self::Clap => Some("clap"),
            Self::Vst3 => Some("vst3"),
        }
    }
}
/// What two formats of one plugin have in common.
type Same = (String, String, census::Kind);
fn same(f: &Found) -> Same {
    let plain = |s: &str| -> String {
        let words = s.split_whitespace().map(str::to_lowercase);
        words.collect::<Vec<_>>().join(" ")
    };
    (plain(&f.name), plain(&f.maker), f.kind)
}
/// Tells of any plugin whether it stands back behind the same one in the other
/// format. `usable` are all that work: one that does not hides nothing.
pub(super) fn hidden<'a>(
    prefer: Prefer,
    usable: impl Iterator<Item = (&'a Path, &'a Found)>,
) -> impl Fn(&Path, &Found) -> bool {
    let first = prefer.ending();
    let ahead: std::collections::HashSet<Same> = usable
        .filter(|x| first.is_some() && kind(x.0) == first)
        .map(|x| same(x.1))
        .collect();
    move |path, f| first.is_some() && kind(path) != first && ahead.contains(&same(f))
}

#[cfg(test)]
mod tests {
    use super::{super::census::Kind, *};

    fn found(name: &str, maker: &str, kind: Kind) -> Found {
        Found {
            id: name.into(),
            name: name.into(),
            maker: maker.into(),
            kind,
            ..Found::default()
        }
    }

    #[test]
    fn one_of_two_formats_stands_back() {
        let [clap, vst] = ["/p/a.clap", "/p/a.vst3"].map(Path::new);
        let all = [
            (clap, found("Warm  Echo", "Ann", Kind::Effect)),
            (vst, found("warm echo", "ann ", Kind::Effect)),
            // Of another maker, of another kind, and in one format alone.
            (vst, found("Warm echo", "Bob", Kind::Effect)),
            (vst, found("Warm echo", "Ann", Kind::Instrument)),
            (vst, found("Room", "Ann", Kind::Effect)),
            (clap, found("Hall", "Ann", Kind::Effect)),
        ];
        let left = |prefer: Prefer| -> Vec<usize> {
            let back = hidden(prefer, all.iter().map(|x| (x.0, &x.1)));
            (0..all.len())
                .filter(|i| !back(all[*i].0, &all[*i].1))
                .collect()
        };
        assert_eq!(left(Prefer::Both), [0, 1, 2, 3, 4, 5]);
        assert_eq!(left(Prefer::Clap), [0, 2, 3, 4, 5]);
        assert_eq!(left(Prefer::Vst3), [1, 2, 3, 4, 5]);
        let mut p = Prefer::Both;
        for want in [Prefer::Clap, Prefer::Vst3, Prefer::Both] {
            p = p.next();
            assert_eq!(p, want);
        }
    }
}
