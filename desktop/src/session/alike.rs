// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether an edit is heard at one place of a track, for the engine, which goes
//! over from what it played to what it plays now only where that differs.
use super::Clip;

/// Whether what these clips sound like between two frames of the timeline is the
/// same. A doubt counts as a difference, which costs a short fade between two
/// equal sounds and nothing else.
/// `reads` tells whether a clip finds the same audio as before in a range of its
/// source.
pub fn alike(
    a: &[Clip],
    b: &[Clip],
    range: (u64, u64),
    reads: impl Fn(&Clip, (u64, u64)) -> bool,
) -> bool {
    let (from, to) = range;
    let sounds = |c: &&Clip| !c.silent && !c.off && c.start < to && c.end() > from;
    let source = |c: &Clip| {
        let at = |x: u64| c.offset + x - c.start;
        (at(from.max(c.start)), at(to.min(c.end())))
    };
    let found = |c: &Clip, all: &[Clip]| all.iter().filter(sounds).any(|o| c.alike(o, range));
    a.iter().filter(sounds).count() == b.iter().filter(sounds).count()
        && a.iter().filter(sounds).all(|c| found(c, b))
        && b.iter().filter(sounds).all(|c| found(c, a) && reads(c, source(c)))
}

impl Clip {
    /// Every field is named, so that a new one has to be decided here.
    fn alike(&self, other: &Self, (from, to): (u64, u64)) -> bool {
        let Self {
            elastic,
            start,
            offset,
            len: _,
            fade_in,
            fade_out,
            silent: _,
            straight: _,
            launch: _,
            blend,
            turn: _,
            curves,
            level,
            brace: _,
            takes: _,
            flow: _,
            off: _,
            comment: _,
            // What they come to is in the audio that the clip plays.
            notes: _,
            reel,
            audio,
            past,
            tail: _,
            tag,
            grid,
            told: _,
            along,
            over,
        } = self;
        let place = |c: &Self| c.start as i64 - c.offset as i64;
        let inside = |c: &Self| c.start <= from && c.end() >= to;
        let whole = *start == other.start && self.len == other.len;
        // Fades lie in frames of the source, apart from `along`.
        let source = |x: u64| (x + offset + along).saturating_sub(*start);
        let (from, to) = (source(from), source(to));
        let same = |a: &Option<(u64, u64)>, b: &Option<(u64, u64)>| {
            let far = |f: &Option<(u64, u64)>| f.is_none_or(|(x, y)| y <= from || x >= to);
            a == b || far(a) && far(b)
        };
        place(self) == place(other)
            && (whole || inside(self) && inside(other))
            && same(fade_in, &other.fade_in)
            && same(fade_out, &other.fade_out)
            && *along == other.along
            && *audio == other.audio
            && *past == other.past
            && *grid == other.grid
            && *level == other.level
            && *blend == other.blend
            && *elastic == other.elastic
            && *curves == other.curves
            && *tag == other.tag
            && *reel == other.reel
            && *over == other.over
    }
}
