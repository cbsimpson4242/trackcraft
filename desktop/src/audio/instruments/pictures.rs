// SPDX-License-Identifier: GPL-3.0-or-later
//! What pages draw, computed by the code that plays it.
use super::{
    analog,
    dsp::{hash, spread, Adsr, TICK},
    motion::{self, MOST},
    operators,
    params::Reader,
    percussion::{Hit, Strike},
    Kind, Patch,
};
use crate::session::rate::Rate;
use crate::audio::modular::dsp::{table, Blend};

/// Pictures are made for this one, wherever they count frames.
const RATE: Rate = Rate::FILE;

/// One cycle of oscillator or operator `i` from 1, at `t` from 0 to 1.
pub fn cycle(p: &Patch, i: usize, t: f32) -> f32 {
    let get = |id: &str| p.get(id).unwrap_or(0.);
    match p.kind {
        Kind::Phase => operators::picture(
            get(&format!("op{i}_bend.shape")) as usize,
            get(&format!("op{i}_bend.bend")) / 100.,
            t,
        ),
        Kind::Wavetable => analog::table_picture(
            get(&format!("osc{i}.table")) as usize,
            Blend::of(get("waves.blend")),
            get(&format!("osc{i}.position")) / 100.,
            t,
        ),
        _ => analog::shape_picture(
            get(&format!("osc{i}.shape")) / 100.,
            get(&format!("osc{i}.width")) / 100.,
            t,
        ),
    }
}
/// One cycle of `n` points for each of the places in the table that oscillator
/// `i` from 1 reads. Places go from 0 to 1.
pub fn stack(p: &Patch, i: usize, places: &[f32], n: usize) -> Vec<Vec<f32>> {
    let get = |id: &str| p.get(id).unwrap_or(0.);
    let own = p.waves.get(i - 1).and_then(|w| w.as_ref()?.table());
    let how = Blend::of(match p.kind {
        Kind::Parts => get("wave.blend"),
        _ => get("waves.blend"),
    });
    let table = match (&own, p.kind) {
        (Some(own), _) => Some(&**own),
        (None, Kind::Parts) => Some(table(get("wave.table") as usize)),
        _ => None,
    };
    let set = get(&format!("osc{i}.table")) as usize;
    let one = |at: f32, t: f32| match table {
        Some(table) => table.blend(how, at, t, table.top(1. / 512.)),
        None => analog::table_picture(set, how, at, t),
    };
    let line = |at: &f32| (0..n).map(|k| one(*at, k as f32 / n as f32)).collect();
    places.iter().map(line).collect()
}
/// The envelope in the group `prefix`.
pub fn envelope(p: &Patch, prefix: &str) -> Adsr {
    let ids = ["attack", "decay", "sustain", "release", "velocity"];
    let values = ids.map(|id| p.get(&format!("{prefix}.{id}")).unwrap_or(0.));
    let hold = match prefix {
        "amp_env" => p.get("more.hold").unwrap_or(0.),
        _ => 0.,
    };
    Adsr {
        hold: RATE.ms(hold),
        ..Reader::new(&values, 120., RATE).envelope().0
    }
}
/// The highest level in each of `n` parts of a hit on the drum voice, from its
/// start until it is over.
pub fn hit(p: &Patch, n: usize) -> Vec<f32> {
    let get = |id: &str| p.get(id).unwrap_or(0.);
    let knobs = ["a", "b", "c", "d", "e", "f"].map(|k| get(&format!("knob.{k}")) / 100.);
    let strike = Strike {
        model: p.alone(),
        decay: get("hit.decay"),
        knobs,
    };
    let len = strike.length(RATE).max(1) as usize;
    let mut out = vec![0f32; n];
    let mut hit = Hit::new(&strike, 1, RATE);
    let mut block = [[0f32; 2]; TICK];
    // Long tails are looked at in part, as nobody sees more of them.
    let most = len.min(RATE.usize() * 3);
    for at in (0..most).step_by(TICK) {
        hit.look(&strike, get("hit.tune") + get("hit.fine") / 100., 0.);
        hit.render(&strike, &mut block);
        let top = block.iter().flatten().fold(0f32, |x, y| x.max(y.abs()));
        let i = (at * n / most).min(n - 1);
        out[i] = out[i].max(top);
    }
    out
}
/// One grain of a picture: where it starts and how long it lasts, as shares of
/// the zone, its level, its place from -1 to 1 and whether it plays backwards.
#[derive(Clone, Copy, Debug)]
pub struct Speck {
    pub at: f32,
    pub len: f32,
    pub level: f32,
    pub side: f32,
    pub back: bool,
}
/// Grains around the playhead of a zone of so many frames, drawn with the same
/// settings as those that are heard.
pub fn cloud(p: &Patch, frames: u64, place: f32) -> Vec<Speck> {
    let get = |id: &str| p.get(id).unwrap_or(0.);
    let (size, density) = (RATE.ms(get("grains.size")), get("grains.density"));
    let count = (size * density / RATE.f32()).ceil().clamp(1., MOST as f32) as u32;
    let whole = frames.max(1) as f32;
    (0..count)
        .map(|i| {
            let draw = |k: u32| spread(hash(77 + k, i));
            let off = RATE.ms(get("spray.position")) * draw(1);
            let ratio = (get("spray.pitch") * draw(2) / 12.).exp2();
            Speck {
                at: (place + off / whole).clamp(0., 1.),
                len: size * ratio / whole,
                level: motion::shape(
                    get("grains.window") as usize,
                    (i as f32 + 0.5) / count as f32,
                ),
                side: get("spray.spread") / 100. * draw(3),
                back: match get("grains.direction") as usize {
                    0 => false,
                    1 => true,
                    _ => draw(4) < 0.,
                },
            }
        })
        .collect()
}
