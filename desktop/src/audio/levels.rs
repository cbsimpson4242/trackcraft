// SPDX-License-Identifier: GPL-3.0-or-later
//! What the mixer view shows beyond peaks: average levels of every track and
//! bus, and the loudness and true peak of the mix. The renderer measures them
//! block by block, ahead of the queue. The audio callback has no part in it.
use super::{
    cells::Row,
    ears::At,
    routing::{Router, MAX_BUSES},
    Frame,
};
use crate::session::Rate;
use crate::audio::exact::Exact;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    Arc,
};
use trackcraft_native::{dsp::Meter, mixer::BlockMixer};

/// Time an average level takes to follow, in seconds.
pub(crate) const WINDOW: f32 = 0.3;
/// Loudness bins of a tenth of a unit, from -70 up.
const BINS: usize = 900;
const FLOOR: f64 = -70.;

pub struct Levels {
    tracks: Row<AtomicU32>,
    buses: Row<AtomicU32>,
    master: AtomicU32,
    short: AtomicU32,
    integrated: AtomicU32,
    peak: AtomicU32,
    again: AtomicBool,
    /// Of the stem types.
    pub types: super::trim::Meters,
    /// Of strips with a tall meter.
    pub ears: super::ears::Ears,
    /// Of layers and pads whose strips are in view.
    pub within: super::within::Within,
}
impl Levels {
    pub fn new(tracks: usize, buses: usize, rate: Rate) -> Self {
        let none = || AtomicU32::new(f32::NEG_INFINITY.to_bits());
        Self {
            tracks: Row::new(tracks, tracks),
            buses: Row::new(buses, MAX_BUSES),
            master: Default::default(),
            short: none(),
            integrated: none(),
            peak: none(),
            again: Default::default(),
            types: Default::default(),
            ears: super::ears::Ears::new(rate),
            within: Default::default(),
        }
    }
    /// Another graph is about to have this many.
    pub(super) fn grow(&self, buses: usize) {
        self.buses.grow(buses);
    }
}
/// Loudness of the mix in LUFS, and its true peak in dBTP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loud {
    pub short: f32,
    pub integrated: f32,
    pub peak: f32,
}
impl Default for Loud {
    fn default() -> Self {
        Self {
            short: f32::NEG_INFINITY,
            integrated: f32::NEG_INFINITY,
            peak: f32::NEG_INFINITY,
        }
    }
}
impl Levels {
    /// Root mean square of the louder channel, as linear gain.
    pub fn track(&self, i: usize) -> f32 {
        let cell = self.tracks.get(i);
        cell.map_or(0., |c| f32::from_bits(c.load(Relaxed)).sqrt())
    }
    pub fn bus(&self, i: usize) -> f32 {
        let cell = self.buses.get(i);
        cell.map_or(0., |c| f32::from_bits(c.load(Relaxed)).sqrt())
    }
    pub fn master(&self) -> f32 {
        f32::from_bits(self.master.load(Relaxed)).sqrt()
    }
    pub fn loud(&self) -> Loud {
        let read = |c: &AtomicU32| f32::from_bits(c.load(Relaxed));
        Loud {
            short: read(&self.short),
            integrated: read(&self.integrated),
            peak: read(&self.peak),
        }
    }
    /// Begin the loudness of the mix again.
    pub fn restart(&self) {
        self.again.store(true, Relaxed);
    }
}

/// The renderer's side.
pub(super) struct Tap {
    pub out: Arc<Levels>,
    rate: Rate,
    meter: Meter,
    /// Tenths of a second of the meter that were counted.
    seen: usize,
    /// Energy and number of blocks by loudness, for the two gates.
    bins: Vec<(f64, u64)>,
    /// Who measures the loudness, where this is no place for it.
    pub away: Option<rtrb::Producer<Frame>>,
}
fn lufs(energy: f64) -> f64 {
    if energy <= 0. {
        f64::NEG_INFINITY
    } else {
        -0.691 + 10. * energy.xlog10()
    }
}
fn square(samples: impl Iterator<Item = [f32; 2]>, n: usize) -> f32 {
    let sum = samples.fold([0f32; 2], |s, f| [s[0] + f[0] * f[0], s[1] + f[1] * f[1]]);
    sum[0].max(sum[1]) / n.max(1) as f32
}
impl Tap {
    pub fn new(out: Arc<Levels>, rate: Rate) -> Self {
        Self {
            out,
            rate,
            meter: Meter::new(rate.hz(), 2, true),
            seen: 0,
            bins: vec![(0., 0); BINS],
            away: None,
        }
    }
    pub fn hear(&mut self, mixer: &BlockMixer, router: Option<&Router>, mix: &[Frame]) {
        self.strips(mixer, router, mix.len());
        let now = square(mix.iter().copied(), mix.len());
        self.follow(mix.len())(&self.out.master, now);
        match &mut self.away {
            None => self.mix(mix),
            Some(tx) => mix.iter().for_each(|f| {
                let _ = tx.push(*f);
            }),
        }
    }
    fn follow(&self, n: usize) -> impl Fn(&AtomicU32, f32) {
        let k = 1. - (-(n as f32) / (self.rate.f32() * WINDOW)).xexp();
        move |cell, now| {
            let old = f32::from_bits(cell.load(Relaxed));
            let next = old + (now - old) * k;
            cell.store(if next < 1e-10 { 0f32 } else { next }.to_bits(), Relaxed);
        }
    }
    /// The tracks and buses that are played here, without the mix.
    pub fn strips(&mut self, mixer: &BlockMixer, router: Option<&Router>, n: usize) {
        let follow = self.follow(n);
        let away = |i: usize| router.is_some_and(|r| r.away(i));
        let stem = |s: &[f32]| square(s.chunks_exact(2).take(n).map(|f| [f[0], f[1]]), n);
        for (i, cell) in self.out.tracks.iter().enumerate() {
            let heard = match router {
                Some(r) => (i < r.tracks()).then(|| r.stem(i)),
                None => mixer.stem(i),
            };
            let Some(s) = heard else { break };
            if !away(i) {
                follow(cell, stem(s));
            }
        }
        if let Some(r) = router {
            for i in (r.tracks()..r.len()).filter(|i| !away(*i)) {
                if let Some(cell) = self.out.buses.get(i - r.tracks()) {
                    follow(cell, stem(r.stem(i)));
                }
            }
        }
        let here = |at| match (at, router) {
            (At::Track(i), _) => !away(i),
            (At::Bus(i), Some(r)) => !away(r.tracks() + i),
            _ => true,
        };
        self.out.ears.hear(n, here, |at| match (at, router) {
            (At::Track(i), Some(r)) => (i < r.tracks()).then(|| r.stem(i)),
            (At::Track(i), None) => mixer.stem(i),
            (At::Bus(i), r) => {
                let r = r.filter(|r| r.tracks() + i < r.len())?;
                Some(r.stem(r.tracks() + i))
            }
        });
    }
    /// Measure the loudness of the mix.
    pub fn mix(&mut self, mix: &[Frame]) {
        if self.out.again.swap(false, Relaxed) {
            self.meter = Meter::new(self.rate.hz(), 2, true);
            self.seen = 0;
            self.bins.fill((0., 0));
        }
        self.meter.push(mix.as_flattened());
        let all = self.meter.energies();
        if all.len() == self.seen {
            return;
        }
        for end in self.seen + 1..=all.len() {
            if end < 4 {
                continue;
            }
            let block = all[end - 4..end].iter().sum::<f64>() / 4.;
            let l = lufs(block);
            if l > FLOOR {
                let bin = (((l - FLOOR) * 10.) as usize).min(BINS - 1);
                self.bins[bin].0 += block;
                self.bins[bin].1 += 1;
            }
        }
        self.seen = all.len();
        let short = match all.len() {
            n if n < 30 => f64::NEG_INFINITY,
            n => lufs(all[n - 30..].iter().sum::<f64>() / 30.),
        };
        let mean = |from: usize| {
            let part = self.bins[from..].iter();
            let (e, n) = part.fold((0., 0), |s, b| (s.0 + b.0, s.1 + b.1));
            (n > 0).then(|| lufs(e / n as f64))
        };
        let gate = mean(0).map_or(0, |l| (((l - 10. - FLOOR) * 10.).max(0.)) as usize);
        let whole = mean(gate.min(BINS - 1)).unwrap_or(f64::NEG_INFINITY);
        let peak = 20. * self.meter.highest().max(1e-9).xlog10();
        for (cell, v) in [
            (&self.out.short, short),
            (&self.out.integrated, whole),
            (&self.out.peak, peak),
        ] {
            cell.store((v as f32).to_bits(), Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::*, *};
    use crate::session::Session;

    fn tone(level: f32, seconds: u32) -> Result<session::Track> {
        let mut t = session::create("Tone".into(), |w| {
            for k in 0..RATE * seconds {
                let x = (k as f32 * 997. / RATE as f32 * std::f32::consts::TAU).sin();
                w.write_sample(x * level)?;
                w.write_sample(x * level)?;
            }
            Ok(())
        })?;
        t.lane.volume = 1.;
        Ok(t)
    }
    fn hear(s: &Session) -> Result<(Arc<Levels>, Vec<Frame>)> {
        let mut graph = Graph::new(s, 0, false)?;
        let out = Arc::new(Levels::new(2, 1, Rate::FILE));
        let mut tap = Tap::new(out.clone(), Rate::FILE);
        let mut buf = [[0.; 2]; BLOCK];
        let mut all = vec![];
        loop {
            let n = graph.block(&mut buf)?;
            if n > 0 {
                tap.hear(&graph.mixer, graph.router.as_ref(), &buf[..n]);
                all.extend_from_slice(&buf[..n]);
            }
            if n < BLOCK {
                return Ok((out, all));
            }
        }
    }
    #[test]
    fn levels_agree_with_the_offline_meter() -> Result<()> {
        let mut s = Session {
            tracks: vec![tone(0.5, 6)?, tone(0.1, 6)?],
            master: 1.,
            ..Session::default()
        };
        for routed in [false, true] {
            if routed {
                let bus = s.routing.add("Bus")?;
                s.tracks[1].lane.routing.output = routing::Output::Bus(bus);
            }
            let (l, all) = hear(&s)?;
            // A sine has an average of its peak over the root of two.
            assert!((l.track(0) - 0.5 / 2f32.sqrt()).abs() < 0.005);
            assert!((l.track(1) - 0.1 / 2f32.sqrt()).abs() < 0.002);
            let bus = if routed { 0.1 / 2f32.sqrt() } else { 0. };
            assert!((l.bus(0) - bus).abs() < 0.002);
            assert!((l.master() - 0.6 / 2f32.sqrt()).abs() < 0.006);
            let mut offline = Meter::new(RATE, 2, true);
            offline.push(all.as_flattened());
            let want = offline.result();
            let got = l.loud();
            assert!((got.integrated as f64 - want.integrated).abs() < 0.05);
            assert!((got.short as f64 - want.short_term_max).abs() < 0.05);
            assert!((got.peak as f64 - want.true_peak_db.unwrap()).abs() < 0.01);
        }
        Ok(())
    }
    #[test]
    fn quiet_parts_do_not_count_and_the_measure_starts_again() {
        let l = Arc::new(Levels::new(2, 1, Rate::FILE));
        let mut tap = Tap::new(l.clone(), Rate::FILE);
        let mut play = |level: f32, blocks: usize| {
            let mut n = 0u32;
            for _ in 0..blocks {
                let mix: Vec<Frame> = (0..BLOCK)
                    .map(|_| {
                        n += 1;
                        let x = (n as f32 * 997. / RATE as f32 * std::f32::consts::TAU).sin();
                        [x * level; 2]
                    })
                    .collect();
                tap.mix(&mix);
            }
            l.loud()
        };
        let seconds = |s: usize| s * RATE as usize / BLOCK;
        let loud = play(0.25, seconds(5));
        let gap = play(0.0001, seconds(5));
        assert!(
            (loud.integrated - gap.integrated).abs() < 0.3,
            "{loud:?} {gap:?}"
        );
        assert!(gap.short < -60.);
        l.restart();
        let next = play(0.025, seconds(4));
        assert!((loud.integrated - next.integrated - 20.).abs() < 0.2);
        assert!((loud.peak - next.peak - 20.).abs() < 0.1);
    }
}
