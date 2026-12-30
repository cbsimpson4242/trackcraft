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
/// The same plugin in its other format.
#[derive(Clone, Debug, PartialEq)]
pub struct Twin {
    pub path: PathBuf,
    pub id: String,
    /// The name of that format.
    pub format: &'static str,
}
#[allow(dead_code)] // Only one of the editors has a page for it.
impl census::Census {
    /// The other format of a plugin in a project, if it works here. That one may
    /// be missing on this computer. Then nobody knows its maker, and it is only
    /// found if a single one here has its name and is of its kind.
    pub fn twin(&self, p: &Plugin) -> Option<Twin> {
        let known = self.files.iter().filter(|e| e.path() == p.path());
        let known = known.flat_map(|e| &e.found).find(|f| f.id == p.id);
        let missing = Found {
            name: p.label.clone(),
            ..Found::default()
        };
        let like = |f: &Found| match known {
            Some(k) => same(f) == same(k),
            None => {
                let instrument = f.kind == census::Kind::Instrument;
                same(f).0 == same(&missing).0 && instrument == (p.instrument && !p.plays_notes())
            }
        };
        let mut all = self
            .usable()
            .filter(|(e, f)| kind(e.path()) != kind(&p.path) && like(f));
        let (e, f) = all.next()?;
        // Of two that are called the same, nobody knows which it was.
        all.all(|x| x.1 == f && x.0.path() == e.path())
            .then(|| Twin {
                path: e.path().into(),
                id: f.id.clone(),
                format: e.format(),
            })
    }
}
impl Plugin {
    /// Take the place of another plugin: what its side inputs listen to, by
    /// their names where both have them, and what the user has set around it.
    pub fn follow(&mut self, old: &Self) {
        self.key = old.key;
        self.further.clone_from(&old.further);
        self.refind_sides();
        self.controls.clone_from(&old.controls);
        self.ring = old.ring;
        self.stack = old.stack;
        self.held = false;
        self.renew();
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
