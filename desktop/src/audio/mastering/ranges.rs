// SPDX-License-Identifier: GPL-3.0-or-later
//! Which parts of a song become files: all of it, one stretch, or one file for
//! each stretch that markers make.
use crate::lang::say;
use crate::session::Session;
use anyhow::Result;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    /// The start and end on the export page.
    #[default]
    Chosen,
    Loop,
    /// The marked time of the arrangement.
    Marked,
    /// From each marker to the next, also what lies before the first.
    Between,
    /// Only what a marker with a name begins. The next marker ends it, also
    /// one without a name.
    Named,
}
impl Which {
    pub const ALL: [Self; 5] = [
        Self::Chosen,
        Self::Loop,
        Self::Marked,
        Self::Between,
        Self::Named,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Chosen => "Page range",
            Self::Loop => "Loop",
            Self::Marked => "Marked time",
            Self::Between => "Between markers",
            Self::Named => "Named markers",
        }
    }
    /// The next or previous one.
    pub fn step(self, d: i32) -> Self {
        let at = Self::ALL.iter().position(|w| *w == self).unwrap_or(0) as i32;
        Self::ALL[(at + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
    pub fn several(self) -> bool {
        matches!(self, Self::Between | Self::Named)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub from: u64,
    pub to: u64,
    /// The name of the marker that it begins at.
    pub name: String,
}
/// What the markers of a song divide it into.
pub fn stretches(s: &Session, named: bool) -> Result<Vec<Stretch>> {
    let end = s.end();
    ensure!(end > 0, "Add audio before mastering");
    let cues = || s.cues.iter().filter(|c| c.frame < end);
    ensure!(cues().count() > 0, "Put markers into the song first");
    let next = |frame: u64| cues().map(|c| c.frame).find(|f| *f > frame).unwrap_or(end);
    let mut out = vec![];
    let first = next(0);
    if !named && !cues().any(|c| c.frame == 0) {
        out.push(Stretch {
            from: 0,
            to: first,
            name: say("Start").into(),
        });
    }
    for (n, c) in cues().enumerate() {
        let name = c.name.trim();
        if named && name.is_empty() {
            continue;
        }
        out.push(Stretch {
            from: c.frame,
            to: next(c.frame),
            name: match name {
                "" => told!("Marker {number}", number = n + 1),
                name => name.into(),
            },
        });
    }
    ensure!(!out.is_empty(), "Give a marker a name first");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_divide_the_song() -> Result<()> {
        let mut s = Session::demo()?;
        let end = s.end();
        assert!(stretches(&s, false).is_err());
        for (at, name) in [
            (1000, "Verse"),
            (5000, ""),
            (9000, "Chorus"),
            (end + 10, "Late"),
        ] {
            s.add_flag(at, name)?;
        }
        let list = |named| -> Result<Vec<(u64, u64, String)>> {
            let all = stretches(&s, named)?.into_iter();
            Ok(all.map(|x| (x.from, x.to, x.name)).collect())
        };
        let of = |a, b, n: &str| (a, b, n.to_string());
        assert_eq!(
            list(false)?,
            [
                of(0, 1000, "Start"),
                of(1000, 5000, "Verse"),
                of(5000, 9000, "Marker 2"),
                of(9000, end, "Chorus")
            ]
        );
        assert_eq!(
            list(true)?,
            [of(1000, 5000, "Verse"), of(9000, end, "Chorus")]
        );
        // All of it, without a gap.
        let all = list(false)?;
        assert!(all.windows(2).all(|w| w[0].1 == w[1].0) && all.last().unwrap().1 == end);
        s.cues.retain(|c| c.name.is_empty());
        assert!(stretches(&s, true).is_err());
        s.cues.clear();
        s.add_flag(0, "All")?;
        assert_eq!(stretches(&s, false)?.len(), 1);
        Ok(())
    }
}
