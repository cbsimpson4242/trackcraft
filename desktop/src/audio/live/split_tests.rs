// SPDX-License-Identifier: GPL-3.0-or-later
//! Both parts of a project together are the project, bit by bit.
use super::*;
use crate::audio::{graph_tests::song, BLOCK};
use crate::session::{
    notefx::{self, Device},
    Sequence,
};
use std::collections::VecDeque;

/// Two parts that go on one after the other, the rest some blocks ahead.
pub(super) struct Two {
    rest: Graph,
    pub live: Graph,
    free: VecDeque<Parcel>,
    /// Steps of any length, or whole blocks.
    pub steps: Option<u64>,
    cue: [Frame; BLOCK],
    /// Heard, but not yet enough for a block: the mix and the cue.
    left: VecDeque<[Frame; 2]>,
    over: bool,
}
impl Two {
    pub fn new(
        s: &Session,
        start: u64,
        cycle: bool,
        seed: u64,
        played: &[usize],
    ) -> Result<Self> {
        let [mut rest, mut live] = Graph::parted(s, start, cycle, played, &Hold::default())?;
        rest.seed(seed);
        live.seed(seed);
        Ok(Self::of(rest, live))
    }
    fn of(rest: Graph, mut live: Graph) -> Self {
        let joint = live.joint.as_mut().unwrap();
        let (back, ahead) = joint.reach();
        let room = (ahead - back) as usize / BLOCK + 4;
        let free = (0..room).map(|_| Parcel::new(joint.strands())).collect();
        joint.window = Window::new(room);
        Self {
            rest,
            live,
            free,
            steps: None,
            cue: [[0.; 2]; BLOCK],
            left: VecDeque::new(),
            over: false,
        }
    }
    pub fn block(&mut self, out: &mut [Frame; BLOCK]) -> Result<usize> {
        while self.left.len() < BLOCK && !self.over {
            let joint = self.live.joint.as_mut().unwrap();
            let (back, ahead) = joint.reach();
            let need = self.live.now as i64 + ahead + BLOCK as i64;
            while joint.window.end().is_none_or(|e| (e as i64) < need) {
                let mut p = self.free.pop_front().unwrap();
                (p.at, p.frames) = (self.rest.now, 0);
                self.rest.joint.as_mut().unwrap().parcel = Some(p);
                let mut none = [[0.; 2]; BLOCK];
                self.rest.turn(&mut none)?;
                let p = self.rest.joint.as_mut().unwrap().parcel.take().unwrap();
                let over = p.frames == 0;
                joint.window.push(p);
                if over {
                    break;
                }
            }
            let most = self.steps.as_mut().map_or(BLOCK, |seed| {
                *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(7);
                let (kind, x) = ((*seed >> 33) as usize % 3, (*seed >> 40) as usize);
                1 + x % [8, 64, BLOCK][kind]
            });
            self.live.joint.as_mut().unwrap().beat.most = most;
            let (mut part, before) = ([[0.; 2]; BLOCK], self.live.now);
            if let Some(n) = self.live.stride(&mut part)? {
                // The last step of the song is the one that is not full.
                self.over = n < (self.live.now - before) as usize || n == 0;
                let both = part[..n].iter().zip(&self.live.cue[..n]);
                self.left.extend(both.map(|(a, b)| [*a, *b]));
            }
            let joint = self.live.joint.as_mut().unwrap();
            while let Some(p) = joint.window.done(self.live.now as i64 + back) {
                self.free.push_back(p);
            }
        }
        let n = self.left.len().min(BLOCK);
        for (i, [a, b]) in self.left.drain(..n).enumerate() {
            (out[i], self.cue[i]) = (a, b);
        }
        Ok(n)
    }
}

/// A bus waits for less than in the whole, and not by a number of blocks.
fn shifted(whole: &Graph, two: &Two) -> bool {
    let routers = (&whole.router, &two.live.router);
    matches!(routers, (Some(a), Some(b)) if a.shifted(b))
}
/// How many nodes were live, and whether the live part was less far behind.
fn compare(
    s: &Session,
    seed: u64,
    played: &[usize],
    (blocks, short): (usize, bool),
) -> Result<(usize, bool)> {
    let mut s = s.clone();
    for &i in played {
        // Stored audio has the curves of notes a little elsewhere. With a note
        // effect that changes nothing the whole plays them as the part does.
        let seq = s.tracks[i].lane.sequence.as_mut();
        let curved = |q: &&mut Sequence| q.notes.iter().any(|n| !n.expression.curves.is_empty());
        if let Some(q) = seq.filter(curved) {
            q.fx.0.push(Device::new(notefx::Kind::Transpose));
        }
    }
    let s = &s;
    let cycle = seed.is_multiple_of(3);
    let start = match seed % 4 {
        0 | 2 => 0,
        1 => 7_777,
        // The end is heard as well.
        _ => s.end().saturating_sub(5_000),
    };
    let mut graph = Graph::new(s, start, cycle)?;
    graph.seed(seed);
    let late = graph.lead();
    // Voices are not to the bit what was stored of them, so steps of any length
    // are held against whole blocks of the same.
    let mut blocks_of = match short {
        true => Some(Two::new(s, start, cycle, seed, played)?),
        false => None,
    };
    let mut two = Two::new(s, start, cycle, seed, played)?;
    if std::env::var_os("SPLIT_SEEDS").is_some() {
        println!("seed {seed}, tracks {played:?} of {}", s.tracks.len());
    }
    two.steps = short.then_some(seed);
    let (mut a, mut b) = ([[0.; 2]; BLOCK], [[0.; 2]; BLOCK]);
    let sooner = two.live.lead() < late;
    if shifted(&graph, &two) {
        // See `what_waits_for_less_settles_to_the_same`.
        return Ok((0, sooner));
    }
    for block in 0..blocks {
        let n = match &mut blocks_of {
            Some(whole) => whole.block(&mut a)?,
            None => graph.block(&mut a)?,
        };
        let m = two.block(&mut b)?;
        assert_eq!(n, m, "seed {seed}, block {block}");
        // The end of the song cuts the last block short for the whole alone, and
        // a lead that is no number of blocks divides one of the live part. Over
        // another length some of what sounds rounds its last bit elsewhere.
        let divided = n < BLOCK || !two.live.lead().is_multiple_of(BLOCK);
        let same = |x: f32, y: f32| x.to_bits() == y.to_bits() || divided && (x - y).abs() < 1e-6;
        let apart = (0..n).find(|i| !same(a[*i][0], b[*i][0]) || !same(a[*i][1], b[*i][1]));
        if let Some(i) = apart {
            let split = &two.live.joint.as_ref().unwrap();
            panic!(
                "seed {seed}, tracks {played:?}, block {block}, frame {i}: {:?} {:?}, {} strands",
                a[i],
                b[i],
                split.strands()
            );
        }
        // What is cued opens within one step, however long that is. Who is
        // further behind has made that step before the first one is heard.
        let open = if (short || sooner) && block == 0 { n } else { 0 };
        // The live part has it in time.
        let open = if graph.router.as_ref().is_some_and(|r| r.cues_late()) { n } else { open };
        let cue = blocks_of.as_ref().map_or(&*graph.cue, |w| &w.cue);
        for (i, (x, y)) in cue[open..n].iter().zip(&two.cue[open..n]).enumerate() {
            let far = (x[0] - y[0]).abs().max((x[1] - y[1]).abs());
            assert!(far < 1e-4, "seed {seed}, cue, block {block}, frame {i}");
        }
        if n < BLOCK {
            break;
        }
    }
    let net = routing::net(&s.awake())?;
    let split = Split::new(&s.awake(), &net, played.iter().copied());
    Ok((split.count(), sooner))
}

#[test]
fn two_parts_of_any_project_give_what_the_whole_does() -> Result<()> {
    let seeds = std::env::var("SPLIT_SEEDS").ok().and_then(|n| n.parse().ok());
    let seeds = seeds.unwrap_or(if cfg!(debug_assertions) { 3 } else { 24 });
    let mut sooner = 0;
    for seed in 1..=seeds {
        let s = song(seed)?;
        let some = seed as usize % s.tracks.len();
        for played in [vec![some], vec![0, some]] {
            sooner += compare(&s, seed, &played, (60, false))?.1 as usize;
        }
    }
    assert!(cfg!(debug_assertions) || sooner > 0);
    Ok(())
}

/// While a bus waits for something late, its devices hear silence, and a gate
/// on it begins to close. One that waits for less hears less of that at the
/// start of a song. That wears off, and then both are the same.
#[test]
fn what_waits_for_less_settles_to_the_same() -> Result<()> {
    for (seed, track) in [(28, 6), (57, 0), (88, 8)] {
        let s = song(seed)?;
        let mut graph = Graph::new(&s, 0, false)?;
        graph.seed(seed);
        let mut two = Two::new(&s, 0, false, seed, &[track])?;
        assert!(shifted(&graph, &two), "seed {seed} shows nothing of this");
        let (mut a, mut b) = ([[0.; 2]; BLOCK], [[0.; 2]; BLOCK]);
        for block in 0..420 {
            let n = graph.block(&mut a)?;
            assert_eq!(n, two.block(&mut b)?, "seed {seed}, block {block}");
            let pairs = a[..n].as_flattened().iter().zip(b[..n].as_flattened());
            let far = pairs.fold(0f32, |m, (a, b)| m.max((a - b).abs()));
            // At -60 dBFS in the first moment, and below -120 dBFS soon after.
            let most = if block < 240 { 1e-3 } else { 1e-6 };
            assert!(far < most, "seed {seed}, block {block}: {far:e}");
        }
    }
    Ok(())
}

#[test]
fn steps_of_any_length_give_the_same() -> Result<()> {
    let seeds = if cfg!(debug_assertions) { 2 } else { 12 };
    for seed in 1..=seeds {
        let mut s = song(seed)?;
        // The room is worked out in whole blocks, and rounded another way in
        // shorter ones. The test of it in `native/src/room.rs` says how far.
        for t in &mut s.tracks {
            t.lane.send = 0.;
            t.lane.curves.retain(|c| c.param != crate::audio::automation::Param::Room);
        }
        let some = seed as usize % s.tracks.len();
        compare(&s, seed, &[some], (120, true))?;
    }
    Ok(())
}
/// A song that is mixed as a whole up to a block and then by another graph, or
/// by two of them while these tracks are played.
fn changed(s: &Session, seed: u64, at: usize, played: Option<&[usize]>) -> Result<Vec<Frame>> {
    let mut whole = Graph::new(s, 0, false)?;
    whole.seed(seed);
    let (mut buf, mut all) = ([[0.; 2]; BLOCK], vec![]);
    for _ in 0..at {
        let n = whole.block(&mut buf)?;
        all.extend_from_slice(&buf[..n]);
    }
    let hold = Hold::of(&whole, &whole);
    let played = match played {
        None => {
            let mut next = Graph::leading(s, 0, false, (hold.lead[1], 0))?;
            let turning = next.marks.against(&whole.marks);
            whole.finish(&mut next);
            whole.veil(&turning, [1., 0.]);
            let n = whole.block(&mut buf)?;
            all.extend_from_slice(&buf[..n]);
            next.succeed(&mut whole, true)?;
            next.veil(&turning, [0., 1.]);
            for _ in at + 1..200 {
                let n = next.block(&mut buf)?;
                all.extend_from_slice(&buf[..n]);
            }
            return Ok(all);
        }
        Some(played) => played,
    };
    let [rest, live] = Graph::parted(s, 0, false, played, &hold)?;
    let mut parts = worker::Parts {
        rest,
        live: Box::new(live),
        media: Arc::new(s.clone()),
        played: played.to_vec(),
        door: None,
    };
    let turning = parts.close(&mut whole);
    let n = whole.block(&mut buf)?;
    all.extend_from_slice(&buf[..n]);
    parts.open(&mut whole, &turning)?;
    parts.live.veil(&turning, [0., 1.]);
    let mut two = Two::of(parts.rest, *parts.live);
    for _ in at + 1..200 {
        let n = two.block(&mut buf)?;
        all.extend_from_slice(&buf[..n]);
    }
    Ok(all)
}
/// Whether these tracks, or anything that is heard with them, are held back for
/// another time once they are live. A track with a gate that hears a later one
/// waits for that in a whole mix, and never while it is played. What lies in such
/// a wait ends softly, and what comes after it begins like that.
pub(super) fn waits_otherwise(s: &Session, played: &[usize]) -> Result<bool> {
    let (mut whole, mut buf) = (Graph::new(s, 0, false)?, [[0.; 2]; BLOCK]);
    for _ in 0..30 {
        whole.block(&mut buf)?;
    }
    let parts = Graph::parted(s, 0, false, played, &Hold::of(&whole, &whole))?;
    Ok(parts.into_iter().any(|mut part| whole.finish(&mut part)))
}
/// How far two of them are apart at most.
pub(super) fn far(a: &[Frame], b: &[Frame]) -> f32 {
    let apart = |(a, b): (&Frame, &Frame)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
    a.iter().zip(b).map(apart).fold(0., f32::max)
}
#[test]
fn two_parts_go_on_from_a_whole_as_another_whole_would() -> Result<()> {
    let (mut count, mut softly) = (0, 0);
    for seed in 1..=if cfg!(debug_assertions) { 2 } else { 60 } {
        let s = song(seed)?;
        let some = seed as usize % s.tracks.len();
        let at = 30 + seed as usize % 7;
        let mut plain = Graph::new(&s, 0, false)?;
        plain.seed(seed);
        let (mut own, mut buf) = (vec![], [[0.; 2]; BLOCK]);
        for _ in 0..200 {
            let n = plain.block(&mut buf)?;
            own.extend_from_slice(&buf[..n]);
        }
        let a = changed(&s, seed, at, None)?;
        // Some of what these songs hold begins anew in every graph that takes
        // over, and says nothing about parts.
        if far(&own, &a) > 1e-3 {
            continue;
        }
        count += 1;
        let b = changed(&s, seed, at, Some(&[some]))?;
        assert_eq!(a.len(), b.len(), "seed {seed}");
        // A track that goes over from its stored sound to voices begins them in
        // the state that they would have by then, which is as good as the same
        // but not to the bit, and fades from the one into the other.
        let most = far(&a, &b);
        if most >= 1e-3 {
            // Only for that reason, and it comes to the same again.
            assert!(waits_otherwise(&s, &[some])?, "seed {seed}, track {some}, after {at} blocks: {most}");
            let end = a.len().min(b.len());
            let rest = far(&a[end - 60 * BLOCK..end], &b[end - 60 * BLOCK..end]);
            assert!(most < 1e-2 && rest < 1e-4, "seed {seed}, track {some}: {most}, then {rest}");
            softly += 1;
        }
    }
    println!("{count} songs go on without a trace, but for {softly} that wait otherwise");
    assert!(softly * 10 < count || cfg!(debug_assertions));
    assert!(cfg!(debug_assertions) || count > 10);
    Ok(())
}

/// Whoever plays by hand hears it as soon after an edit as before.
#[test]
fn an_edit_makes_nothing_later_that_is_played() -> Result<()> {
    let mut late = 0;
    for seed in 1..=60 {
        let s = song(seed)?;
        let some = [seed as usize % s.tracks.len()];
        let [rest, live] = Graph::parted(&s, 0, false, &some, &Hold::default())?;
        let hold = Hold {
            live: live.held(&s),
            ..Hold::of(&rest, &live)
        };
        let again = Graph::parted(&s, 0, false, &some, &hold)?;
        assert_eq!(again.map(|g| g.lead()), [rest.lead(), live.lead()], "seed {seed}");
        late += usize::from(rest.lead() > live.lead());
    }
    assert!(late > 10, "{late}");
    Ok(())
}
