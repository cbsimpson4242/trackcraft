// SPDX-License-Identifier: GPL-3.0-or-later
//! How much room a machine needs for the parts that it will be given.
//!
//! Looking at all parts takes its time where there are many, as for every key
//! of every zone of a sampler. So it is done once for each of them, and who
//! needs room for several joins what was found.
use super::*;

/// The most of everything that some parts ask for. Nothing is asked for by none.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in super::super) struct Room {
    pub(super) plain: bool,
    pub(super) raw: bool,
    pub(super) slice: Option<i64>,
    pub(super) hits: Option<(usize, i64)>,
    pub(super) laid: Option<(usize, u32)>,
    pub(super) sung: Option<(usize, u32)>,
    pub(super) weave: Option<weave::Needs>,
    pub(super) grain: Option<(usize, usize)>,
}
fn pair<A: Ord + Default, B: Ord + Default>(a: &mut Option<(A, B)>, b: (A, B)) {
    let old = a.take().unwrap_or_default();
    *a = Some((old.0.max(b.0), old.1.max(b.1)));
}
impl Room {
    /// For any part of these scores. The kernels that they read with are made
    /// as well.
    pub fn of<'a>(scores: impl Iterator<Item = &'a Score>) -> Self {
        let mut all = Self::default();
        for s in scores {
            for i in 0..s.parts.len() {
                match Kind::of(s, i) {
                    Kind::Idle => {}
                    Kind::Plain => all.plain = true,
                    Kind::Raw => {
                        cuts::Raw::needs(s, i);
                        all.raw = true;
                    }
                    Kind::Slice => all.slice = all.slice.max(Some(cuts::Slice::needs(s, i))),
                    Kind::Hits => pair(&mut all.hits, cuts::Hits::needs(s, i)),
                    Kind::Laid => pair(&mut all.laid, laid::Laid::needs(s, i)),
                    Kind::Sung => pair(&mut all.sung, sung::Sung::needs(s, i)),
                    Kind::Weave => all.weave.get_or_insert_default().add(s, i),
                    Kind::Grain => pair(&mut all.grain, grain::Grain::needs(s)),
                }
            }
        }
        all
    }
    pub fn join(mut self, other: &Self) -> Self {
        self.plain |= other.plain;
        self.raw |= other.raw;
        self.slice = self.slice.max(other.slice);
        other.hits.into_iter().for_each(|o| pair(&mut self.hits, o));
        other.laid.into_iter().for_each(|o| pair(&mut self.laid, o));
        other.sung.into_iter().for_each(|o| pair(&mut self.sung, o));
        other
            .grain
            .into_iter()
            .for_each(|o| pair(&mut self.grain, o));
        if let Some(o) = &other.weave {
            self.weave.get_or_insert_default().join(o);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(mode: Mode, (len, cents): (u64, i32), formants: bool) -> Score {
        let parts = vec![
            Part {
                s: (0, 9_600),
                t: (0, len),
            },
            Part {
                s: (9_600, 12_000),
                t: (len, len + 2_400),
            },
        ];
        let recipe = Recipe {
            rate: Rate::FILE,
            region: (0, 12_000),
            mirror: None,
            style: Style {
                mode,
                formants,
                ..Style::fresh()
            },
            cents,
            bend: vec![],
            formant: 0,
            glide: vec![],
            throat: vec![],
            curves: vec![],
            cells: vec![],
            voice: None,
        };
        Score::new(
            recipe,
            parts,
            &[(0, 0), (9_600, len), (12_000, len + 2_400)],
        )
    }
    #[test]
    fn what_is_found_apart_and_joined_is_what_is_found_together() {
        let all: Vec<_> = Mode::ALL
            .into_iter()
            .filter(|m| !matches!(m, Mode::Mix | Mode::Light | Mode::Cycle | Mode::Voice))
            .flat_map(|m| {
                let ways = [(4_800, 0), (19_200, 300), (30_000, -1_200), (9_600, 0)];
                ways.map(|w| score(m, w, w.1 > 0))
            })
            .collect();
        let together = Room::of(all.iter());
        let apart = |all: &mut dyn Iterator<Item = &Score>| {
            all.map(|s| Room::of(std::iter::once(s)))
                .fold(Room::default(), |a, b| a.join(&b))
        };
        assert_eq!(apart(&mut all.iter()), together);
        assert_eq!(apart(&mut all.iter().rev()), together);
        assert!(together.plain && together.raw);
        assert!(together.slice.is_some() && together.hits.is_some());
        assert!(together.weave.is_some() && together.grain.is_some());
        assert_eq!(Room::of(all[..0].iter()), Room::default());
    }
}
