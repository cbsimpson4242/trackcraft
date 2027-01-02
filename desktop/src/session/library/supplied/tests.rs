// SPDX-License-Identifier: GPL-3.0-or-later
//! Every sound is measured and held to the aims of its category.
//!
//! Whoever makes or changes one lets this say what it is like, without a new
//! build for each change of the texts. An empty `ONLY` is all of them:
//!
//! ```text
//! SUPPLIED=/path/to/supplied/text ONLY=polysynth cargo test --release what_the_sounds_are_like -- --ignored --nocapture
//! ```
use super::{aims::*, manner::*, measure::*, sheet::Sheet, worth::*, *};
use crate::audio::{automation::Param, modular};
use query::{Facet, Filter};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Mutex, OnceLock,
    },
};

mod ears;
mod first;

/// What was found of one sound.
#[derive(Clone, Debug, Default)]
struct Found {
    loud: f64,
    /// Of the chord of eight.
    peak: f64,
    /// Cents off at the three keys, and the share that is in tune.
    cents: [f64; 3],
    own: [f64; 3],
    rise: f64,
    fall: f64,
    ring: f64,
    end: f64,
    weight: f64,
    motion: f64,
    /// The same only for as long as it sounds.
    stirs: f64,
    wide: f64,
    lost: f64,
    /// What velocity, the wheel, pressure and a slide change.
    struck: f64,
    touched: [f64; 3],
    /// Each control: what a quarter turn changes, and the quietest and the
    /// highest place on its whole way.
    knobs: Vec<(String, f64, f64, f64)>,
    rest: f64,
    cost: f64,
    /// Levels of thirds of octaves, when it begins and later on.
    shape: Vec<f64>,
}
impl Found {
    /// What one note tells that is held and then let go of.
    fn held(&mut self, pcm: &[f32]) -> Vec<Bands> {
        let f = self;
        let env = envelope(pcm);
        let (held, most) = (
            (HELD * 100.) as usize,
            env.iter().fold(-180f64, |m, x| m.max(*x)),
        );
        let at = |x: f64| env.iter().position(|e| *e >= most + x).unwrap_or(0);
        f.rise = at(-6.) as f64 * 10.;
        let second = &env[95..105];
        f.fall = second.iter().sum::<f64>() / 10. - most;
        let last = |env: &[f64]| env.iter().rposition(|e| *e > most - 40.).unwrap_or(0);
        f.ring = match last(&env[..held]) {
            i if i + 2 >= held => EVER,
            i => i as f64 * 10.,
        };
        let last = last(&env);
        f.end = (last + 1).saturating_sub(held) as f64 * 10.;
        let pics = pictures(&pcm[..(HELD * (RATE * 2) as f64) as usize]);
        f.weight = weight(&mean(&pics));
        f.motion = motion(&pics[12..]);
        f.stirs = stirs(&pcm[..(HELD * (RATE * 2) as f64) as usize], &pics, f.fall, f.ring);
        pics
    }
}
/// Calls a function for each of so many things on all cores, and gives back
/// what came of it in their order.
pub fn each<T: Send>(n: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let (next, out) = (AtomicUsize::new(0), Mutex::new(vec![]));
    let hands = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..hands.min(n) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Relaxed);
                if i >= n {
                    break;
                }
                let one = work(i);
                out.lock().unwrap().push((i, one));
            });
        }
    });
    let mut out = out.into_inner().unwrap();
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

/// Seconds that the key is held where a sound is looked at closely.
const HELD: f64 = 2.5;
/// And where two takes of it are compared.
const SHORT: f64 = 0.8;
const BOTH: f64 = 1.3;

fn rack(s: &Sound) -> Result<Rack> {
    if s.name.starts_with("first: ") {
        let all = factory::all();
        let i = all.iter().find(|i| i.id == s.lines[0]).context("gone")?;
        let Origin::Factory(thing) = i.origin else {
            bail!("no factory");
        };
        return Ok(thing.content()?.rack().context("no devices")?.clone());
    }
    Ok(s.content()?.rack().context("no devices")?.clone())
}
fn measured(s: &Sound, aim: &Aim) -> Result<Found> {
    let rack = rack(s)?;
    let mut f = Found::default();
    let middle = aim.keys[1];
    let play = |rack: &Rack, keys: &[Key], long: f64| hear(&stage(rack, keys, long)?, long, long);
    // One note, held and let go of.
    let all = HELD + REST;
    let note = keys(&[middle], HARD, HELD);
    let (pcm, took) = hear(&stage(&rack, &note, all)?, HELD, all)?;
    f.cost = took.as_secs_f64() / (pcm.len() as f64 / (RATE * 2) as f64);
    f.rest = rest(&pcm)? - HELD;
    let pics = f.held(&pcm);
    (f.wide, f.lost) = width(&pcm);
    let (early, late) = (mean(&pics[..4]), mean(&pics[20..40]));
    let thirds = |b: &Bands| -> Vec<f64> {
        let top = b.iter().fold(-180f64, |m, x| m.max(*x));
        let pair = b
            .chunks(2)
            .map(|c| c.iter().fold(-180f64, |m, x| m.max(*x)));
        pair.map(|x| (x - top).max(-45.)).collect()
    };
    f.shape = thirds(&early);
    f.shape.extend(thirds(&late));
    for (i, key) in aim.keys.into_iter().enumerate() {
        let (pcm, _) = play(&rack, &keys(&[key], HARD, 1.2), 1.2)?;
        (f.cents[i], f.own[i]) = pitch(&pcm, 0.02, key);
    }
    let (pcm, _) = play(&rack, &keys(aim.chord, HARD, 1.5), 1.5)?;
    f.loud = loud(&pcm).0;
    let eight = EIGHT.map(|d| (middle as i32 + d) as u8);
    let (pcm, _) = play(&rack, &keys(&eight, FULL, 1.5), 1.8)?;
    f.peak = loud(&pcm).1;
    // What changes it.
    let look =
        |rack: &Rack, k: Key| -> Result<Vec<Bands>> { Ok(pictures(&play(rack, &[k], BOTH)?.0)) };
    let plain = keys(&[middle], HARD, SHORT)[0];
    let base = look(&rack, plain)?;
    let soft = look(
        &rack,
        Key {
            velocity: SOFT,
            ..plain
        },
    )?;
    let full = look(
        &rack,
        Key {
            velocity: FULL,
            ..plain
        },
    )?;
    f.struck = change(&soft, &full);
    let mut wheel = rack.clone();
    if let Some(m) = wheel.modulation.list.iter_mut().find(|m| m.name == "Wheel") {
        m.params[3] = 1.;
        f.touched[0] = change(&base, &look(&wheel, plain)?);
    }
    f.touched[1] = change(
        &base,
        &look(
            &rack,
            Key {
                touch: 100,
                ..plain
            },
        )?,
    );
    f.touched[2] = change(
        &base,
        &look(
            &rack,
            Key {
                timbre: 100,
                ..plain
            },
        )?,
    );
    f.knobs = knobs(&rack, &|r| Ok(play(r, &[plain], BOTH)?.0), &base)?;
    Ok(f)
}
/// Turns every control of the first page.
fn knobs(
    rack: &Rack,
    play: &dyn Fn(&Rack) -> Result<Vec<f32>>,
    base: &[Bands],
) -> Result<Vec<(String, f64, f64, f64)>> {
    if !rack.modular.nodes.is_empty() {
        return hands(rack, play, base);
    }
    let Some(preset::rack::Voice::Collected(patch, _)) = &rack.voice else {
        return Ok(vec![]);
    };
    let Some(page) = patch.remotes.0.first() else {
        return Ok(vec![]);
    };
    let mut out = vec![];
    for slot in page.slots.iter().flatten() {
        if let Param::Patch { id, .. } = &slot.param {
            let (most, quiet, peak) = turned(rack, patch, id, play, base)?;
            out.push((slot.name.clone(), most, quiet, peak));
        }
    }
    Ok(out)
}
/// What the knobs of a patch do from one end to the other.
fn hands(
    rack: &Rack,
    play: &dyn Fn(&Rack) -> Result<Vec<f32>>,
    base: &[Bands],
) -> Result<Vec<(String, f64, f64, f64)>> {
    let all = rack.modular.nodes.iter().enumerate();
    let all = all.filter(|(_, n)| n.kind == crate::audio::modular::Kind::Macro);
    let one = |(i, n): (usize, &crate::audio::modular::Node)| {
        let (mut most, mut quiet, mut peak) = (0f64, 0f64, -180f64);
        for to in [0., 1.] {
            let mut rack = rack.clone();
            rack.modular.nodes[i].params[0] = to;
            let pcm = play(&rack)?;
            most = most.max(change(base, &pictures(&pcm)));
            let (l, p) = loud(&pcm);
            (quiet, peak) = (quiet.min(l), peak.max(p));
        }
        Ok((n.name.clone(), most, quiet, peak))
    };
    all.map(one).collect()
}
/// What a quarter turn of a setting changes, and the quietest and the highest
/// place on its whole way.
fn turned(
    rack: &Rack,
    patch: &instruments::Patch,
    id: &str,
    play: &dyn Fn(&Rack) -> Result<Vec<f32>>,
    base: &[Bands],
) -> Result<(f64, f64, f64)> {
    let p = patch
        .kind
        .layout()
        .param(patch.kind.layout().find(id).context("gone")?);
    let now = patch.get(id).context("gone")?;
    let to = |norm: f32| -> Result<Vec<f32>> {
        let (mut rack, mut patch) = (rack.clone(), Box::new(patch.clone()));
        patch.set(id, p.plain(norm));
        rack.voice = Some(preset::rack::Voice::Collected(patch, vec![]));
        play(&rack)
    };
    let at = p.norm(now);
    let (mut most, mut quiet, mut peak) = (0f64, 0f64, -180f64);
    // What goes in steps is turned by one of them at least.
    let step = match p.whole() {
        true => (1. / (p.max - p.min)).max(TURN),
        false => TURN,
    };
    let shut = match id.ends_with("cutoff") && at > TURN {
        true => TURN,
        false => 0.,
    };
    for (norm, near) in [
        (at - step, true),
        (at + step, true),
        (shut, false),
        (1., false),
    ] {
        if near && !(-0.01..=1.01).contains(&norm) && most > 0. {
            continue;
        }
        let pcm = to(norm.clamp(0., 1.))?;
        if near {
            most = most.max(change(base, &pictures(&pcm)));
        }
        let (l, p) = loud(&pcm);
        let l = if near && norm < shut { 0. } else { l };
        (quiet, peak) = (quiet.min(l), peak.max(p));
    }
    Ok((most, quiet, peak))
}
/// What each setting named in a file would do as a control of a sound. The
/// lines of the file are the kind of the instrument, the setting and a name.
fn pool(s: &Sound, aim: &Aim, file: &str) -> Result<Vec<String>> {
    let rack = rack(s)?;
    let Some(preset::rack::Voice::Collected(patch, _)) = &rack.voice else {
        return Ok(vec![]);
    };
    let plain = keys(&[aim.keys[1]], HARD, SHORT);
    let play = |r: &Rack| Ok(hear(&stage(r, &plain, BOTH)?, BOTH, BOTH)?.0);
    let base = pictures(&play(&rack)?);
    let kind = format!("{:?} ", patch.kind);
    let lines = file.lines().filter_map(|l| l.strip_prefix(&kind));
    let one = |line: &str| {
        let id = line.split(' ').next().unwrap_or_default();
        let (most, quiet, peak) = turned(&rack, patch, id, &play, &base)?;
        Ok(format!(
            "POOL {} | {line} | {most:.2} {quiet:.0} {peak:.1}",
            s.name
        ))
    };
    lines.map(one).collect()
}
/// What is not as the aim wants it, in words.
fn faults(s: &Sound, f: &Found, a: &Aim) -> Sheet {
    // A patch has the knobs that its idea needs, and no wheel.
    let (hands, felt_by) = match s.sort {
        Sort::Patch(_) => (1..=8, 1),
        _ => (8..=8, 2),
    };
    let mut out = Sheet::default();
    // What is over at once is as loud as its peak lets it be.
    let brief = matches!(a.category, "Percussion" | "Effect") && f.ring < 400.;
    let brief = brief && f.peak > BRIEF && f.loud < a.loud.0;
    if !brief {
        out.inside(f.loud, a.loud, 1.4, format!("loud {:.1}", f.loud));
    }
    out.most(f.peak, -ROOM, 0.3, format!("peak {:.1}", f.peak));
    // What plays a tune of its own under one key is not in tune with that key.
    let tuned = a.tuned.filter(|_| !s.tags.contains(&"melodic"));
    if let Some((cents, own)) = tuned {
        for i in 0..3 {
            let off = f.cents[i].abs();
            out.most(off, cents, cents * 0.5, format!("cents{i} {off:.0}"));
            out.least(f.own[i], own, 0.2, format!("own{i} {:.2}", f.own[i]));
        }
    }
    out.ratio(f.rise, a.rise, format!("rise {:.0}", f.rise));
    out.inside(f.fall, a.fall, 1.5, format!("fall {:.1}", f.fall));
    out.ratio(f.ring, a.ring, format!("ring {:.0}", f.ring));
    out.ratio(f.end, a.end, format!("end {:.0}", f.end));
    out.ratio(f.weight, a.weight, format!("weight {:.0}", f.weight));
    says(&mut out, &s.tags, &BRIGHTNESS, brightness(f.weight, a.bright));
    says(&mut out, &s.tags, &MOVEMENT, movement(f.stirs, f.fall, f.ring));
    out.most(f.lost, a.mono, 1., format!("mono {:.1}", f.lost));
    out.least(f.struck, STRUCK, 1.5, format!("velocity {:.1}", f.struck));
    let mut felt = f.touched;
    felt.sort_by(|a, b| b.total_cmp(a));
    let text = format!("touched {:.1?}", f.touched);
    out.least(felt[felt_by - 1], TOUCHED, 1., text);
    out.want(
        hands.contains(&f.knobs.len()),
        format!("{} controls", f.knobs.len()),
    );
    for (name, turned, quiet, peak) in &f.knobs {
        out.least(*turned, TURNED, 0.5, format!("[{name}] turned {turned:.1}"));
        out.want(*quiet >= SILENT, format!("[{name}] silent {quiet:.0}"));
        out.want(*peak <= -ROOM, format!("[{name}] peak {peak:.1}"));
    }
    out.want(f.rest <= REST, format!("rest {:.1}", f.rest));
    out.want(f.cost <= COST, format!("cost {:.3}", f.cost));
    out
}
/// How far two sounds of one category are apart. One is three decibels
/// in every third of an octave, or an attack or end three times as long, or some
/// of each.
fn apart(a: &Found, b: &Found) -> f64 {
    let n = a.shape.len() as f64;
    let shape = a.shape.iter().zip(&b.shape).map(|(x, y)| (x - y).abs());
    let times = |x: f64, y: f64| ((x + 15.) / (y + 15.)).log2().abs() / 1.6;
    shape.sum::<f64>() / n / 3.
        + times(a.rise, b.rise)
        + times(a.ring, b.ring) * 0.5
        + times(a.end, b.end) * 0.5
        + (a.fall.max(-40.) - b.fall.max(-40.)).abs() / 15.
        + (a.motion - b.motion).abs() / 3.
        + (a.wide.max(-30.) - b.wide.max(-30.)).abs() / 20.
}

/// What was there before, as if it stood in a text. The plain devices are left
/// out, and the sounds of single pads, which are parts of kits.
fn first() -> &'static [Sound] {
    use factory::Thing as T;
    static ALL: OnceLock<Vec<Sound>> = OnceLock::new();
    let word = |x: &str| -> &'static str { Box::leak(x.to_string().into_boxed_str()) };
    let one = |i: Item| -> Option<Sound> {
        let Origin::Factory(thing) = i.origin else {
            return None;
        };
        let sort = match thing {
            T::Instrument(instruments::Kind::Drums, Some(_)) => Sort::Kit,
            T::Instrument(kind, Some(_)) => Sort::Instrument(kind),
            T::Module(kind, Some(_)) => Sort::Effect(kind),
            T::Row(_) => Sort::Row,
            T::NoteRow(_) => Sort::Notes,
            T::Patch(n) if modular::preset_is_notes(n) => Sort::Patch(Role::Notes),
            T::Patch(n) if modular::preset_is_effect(n) => Sort::Patch(Role::Effect),
            T::Patch(_) => Sort::Patch(Role::Instrument),
            _ => return None,
        };
        let category = match (sort, i.about.category.as_str()) {
            (Sort::Instrument(instruments::Kind::Drum), _) => "Percussion",
            (Sort::Instrument(_) | Sort::Patch(Role::Instrument), c) if aim(c).is_none() => {
                match c {
                    "Drums" => "Percussion",
                    _ => "Texture",
                }
            }
            (_, c) => word(c),
        };
        Some(Sound {
            sort,
            name: word(&format!("first: {}", i.about.name)),
            category,
            tags: i.about.tags.iter().map(|t| word(t)).collect(),
            about: word(&i.about.comment),
            lines: vec![word(&i.id)],
        })
    };
    ALL.get_or_init(|| factory::all().into_iter().filter_map(one).collect())
}
#[test]
#[ignore = "writes every setting that there is, for whoever makes sounds"]
fn what_can_be_set() {
    let Some(path) = std::env::var_os("SETTINGS") else {
        return;
    };
    let mut text = String::new();
    for kind in instruments::Kind::ALL {
        writeln!(text, "== {kind:?}").unwrap();
        let l = kind.layout();
        for i in (0..l.len()).filter(|i| instruments::pad_at(kind, *i).is_none_or(|p| p.0 == 0)) {
            let p = l.param(i);
            let ends = [p.min, p.max, p.default];
            writeln!(text, "{} {ends:?} {:?}", l.id(i), p.unit).unwrap();
        }
    }
    std::fs::write(path, text).unwrap();
}

#[test]
#[ignore = "tells whoever makes sounds what they are like"]
fn what_the_sounds_are_like() {
    let Ok(only) = std::env::var("ONLY") else {
        return;
    };
    let named = |s: &Sound| {
        matches!(s.sort, Sort::Instrument(_) | Sort::Patch(Role::Instrument)) && wanted(s, &only)
    };
    let old = first().iter().filter(|_| std::env::var_os("FIRST").is_some());
    let chosen: Vec<&Sound> = all().iter().chain(old).filter(|s| named(s)).collect();
    let begun = std::time::Instant::now();
    let found = each(chosen.len(), |i| {
        let s = chosen[i];
        let aim = aim(s.category).with_context(|| format!("no aim for {}", s.category))?;
        Ok((measured(s, aim)?, aim))
    });
    let mut text = String::new();
    if let Some(file) = std::env::var_os("POOL") {
        let file = std::fs::read_to_string(file).unwrap();
        let all = each(chosen.len(), |i| {
            pool(chosen[i], aim(chosen[i].category).unwrap(), &file)
        });
        for lines in all.into_iter().flatten() {
            writeln!(text, "{}", lines.join("\n")).unwrap();
        }
    }
    for (s, f) in chosen.iter().zip(&found) {
        match f {
            Err::<_, anyhow::Error>(e) => writeln!(text, "{}: BROKEN {e:#}", s.name),
            Ok((f, a)) => writeln!(
                text,
                "{} [{}] loud {:.1} peak {:.1} cents {:?} own {:.2?} rise {:.0} fall {:.1} ring {:.0} end {:.0} weight {:.0} move {:.1} stirs {:.2} wide {:.0}/{:.1} vel {:.1} touch {:.1?} rest {:.1} cost {:.3}\n    WRONG {}",
                s.name, s.category, f.loud, f.peak, f.cents, f.own, f.rise, f.fall, f.ring, f.end, f.weight,
                f.motion, f.stirs, f.wide, f.lost, f.struck, f.touched, f.rest, f.cost,
                faults(s, f, a).wrong.join("; "),
            ),
        }
        .unwrap();
    }
    for (i, a) in found.iter().enumerate() {
        for (j, b) in found.iter().enumerate().skip(i + 1) {
            if let (Ok((a, x)), Ok((b, y))) = (a, b) {
                let d = apart(a, b);
                if x.category == y.category && d < APART {
                    let (a, b) = (chosen[i].name, chosen[j].name);
                    writeln!(text, "NEAR {d:.2}: {a} / {b}").unwrap();
                }
            }
        }
    }
    println!("{text}{} sounds in {:.1?}", chosen.len(), begun.elapsed());
}

fn wanted(s: &Sound, only: &str) -> bool {
    let text = format!("{:?} {} {}", s.sort, s.category, s.name).to_lowercase();
    only.to_lowercase()
        .split(',')
        .any(|o| text.contains(o.trim()))
}
#[test]
#[ignore = "tells whoever makes them what effects, kits, note effects and modulators are like"]
fn what_the_others_are_like() {
    let Ok(only) = std::env::var("ONLY") else {
        return;
    };
    let chosen: Vec<&Sound> = all().iter().filter(|s| wanted(s, &only)).collect();
    let begun = std::time::Instant::now();
    let plain = counted(&played(&notefx_plain()).unwrap());
    let found = each(chosen.len(), |i| other(chosen[i], &plain));
    let mut near = vec![];
    for (s, f) in chosen.iter().zip(&found) {
        match f {
            Err(e) => println!("{}: BROKEN {e:#}", s.name),
            Ok((text, sheet, ..)) => {
                println!("{} {text}\n    WRONG {}", s.name, sheet.wrong.join("; "))
            }
        }
    }
    for i in 0..chosen.len() {
        for j in i + 1..chosen.len() {
            let (Ok((_, _, a, _)), Ok((_, _, b, _))) = (&found[i], &found[j]) else {
                continue;
            };
            if chosen[i].sort == chosen[j].sort {
                let far = a.apart(b);
                near.push((
                    far / a.least(),
                    format!("{far:.2}: {} / {}", chosen[i].name, chosen[j].name),
                ));
            }
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (x, text) in near.iter().take(25).filter(|n| n.0 < 2.) {
        println!("NEAR{} {text}", if *x < 1. { "!" } else { "" });
    }
    println!("{} sounds in {:.1?}", chosen.len(), begun.elapsed());
}
fn notefx_plain() -> crate::session::notefx::Chain {
    use crate::session::notefx;
    let mut c = notefx::Chain::default();
    c.0.push(notefx::Device::new(notefx::Kind::Transpose));
    c
}
/// What two of one sort are compared by.
enum Mark {
    /// An instrument, which has to differ from those of its category.
    Sounds(&'static str, Box<Found>),
    Shape(Vec<f64>, f64),
    Moves(Moved),
}
impl Mark {
    fn apart(&self, other: &Mark) -> f64 {
        match (self, other) {
            (Mark::Shape(a, _), Mark::Shape(b, _)) => {
                let all = a.iter().zip(b).map(|(a, b)| (a - b).abs());
                all.sum::<f64>() / a.len().min(b.len()).max(1) as f64
            }
            (Mark::Moves(a), Mark::Moves(b)) => moved_apart(a, b),
            (Mark::Sounds(x, a), Mark::Sounds(y, b)) if x == y => apart(a, b),
            _ => f64::MAX,
        }
    }
    fn least(&self) -> f64 {
        match self {
            Mark::Shape(_, least) => *least,
            Mark::Moves(_) => MOVES_APART,
            Mark::Sounds(..) => APART,
        }
    }
}
/// What is found of something that is no instrument, what is wrong with it, and
/// what it is compared by.
fn other(s: &Sound, plain: &Notes) -> Result<(String, Sheet, Mark, String)> {
    let rack = rack(s)?;
    Ok(match s.sort {
        Sort::Effect(_) | Sort::Row | Sort::Patch(Role::Effect) => {
            let mut w = worth(&rack)?;
            let wrong = worth::judged(s, &w);
            let mark = Mark::Shape(std::mem::take(&mut w.shape), EFFECTS_APART);
            let text = format!(
                "{:+.1} LU, changes {:.1} dB, width {:+.1} dB, rings {:.2} s",
                w.more, w.change, w.wide, w.tail
            );
            (format!("{w:.2?}"), wrong, mark, text)
        }
        Sort::Notes | Sort::Patch(Role::Notes) => {
            let mut n = counted(&played(&rack.notes)?);
            let wrong = noted(s, plain, &n);
            let mark = Mark::Shape(std::mem::take(&mut n.shape), NOTES_APART);
            let text = format!(
                "{} notes of {}, {:.2} beats long, velocity {:.0}",
                n.count, plain.count, n.long, n.velocity
            );
            (format!("{n:.2?}"), wrong, mark, text)
        }
        Sort::Modulator(_) => {
            let m = moved(&rack)?;
            let all = moves(&m);
            let text = format!("moves {:.0} dB, {:.1} turns a second", all[0], all[1]);
            (format!("{all:.2?}"), led(s, &m), Mark::Moves(m), text)
        }
        Sort::Kit => {
            let mut k = kitted(&rack)?;
            let wrong = beaten(s, &k);
            let mark = Mark::Shape(std::mem::take(&mut k.shape), KITS_APART);
            let text = format!(
                "{:.1} LUFS, weight at {:.0} Hz, pads ring {:.0} ms",
                k.loud, k.weight, k.ring
            );
            (format!("{k:.1?}"), wrong, mark, text)
        }
        Sort::Instrument(_) | Sort::Patch(_) => bail!("an instrument"),
    })
}

// ---------------------------------------------------------- what has to hold

/// What was found of a sound, for its own test, for the distances in a category
/// over all instruments, and for the list of whoever listens.
struct Heard {
    sheet: Sheet,
    mark: Mark,
    text: String,
}
/// Measures one sort. What several tests ask for is done once.
fn heard(sort: &'static str) -> Arc<Vec<(&'static Sound, Result<Heard, String>)>> {
    type All = Arc<Vec<(&'static Sound, Result<Heard, String>)>>;
    static DONE: Mutex<BTreeMap<&str, Arc<OnceLock<All>>>> = Mutex::new(BTreeMap::new());
    let mine = DONE.lock().unwrap().entry(sort).or_default().clone();
    mine.get_or_init(|| {
        let chosen = all().iter().filter(|s| group(s) == sort);
        let chosen: Vec<&Sound> = chosen.collect();
        let plain = counted(&played(&notefx_plain()).unwrap());
        // What it costs is the least of a few runs, as the machine has other
        // work as well.
        let one = |i: usize| -> Result<Heard, String> {
            let mut runs = (0..3).map(|_| look(chosen[i], &plain));
            let cheap = |h: &Result<Heard>| match h {
                Ok(h) => !h.sheet.wrong.iter().any(|w| w.starts_with("cost")),
                Err(_) => true,
            };
            let mut last = runs.next().unwrap();
            while !cheap(&last) {
                match runs.next() {
                    Some(next) => last = next,
                    None => break,
                }
            }
            last.map_err(|e| format!("{e:#}"))
        };
        let found = each(chosen.len(), one);
        Arc::new(chosen.into_iter().zip(found).collect())
    })
    .clone()
}
fn look(s: &Sound, plain: &Notes) -> Result<Heard> {
    if let Sort::Instrument(_) | Sort::Patch(Role::Instrument) = s.sort {
        let aim = aim(s.category).with_context(|| format!("no aim for {}", s.category))?;
        let f = measured(s, aim)?;
        let text = format!(
            "{:.1} LUFS, rises in {:.0} ms, {:.0} dB a second later, weight at {:.0} Hz",
            f.loud,
            f.rise,
            f.fall.max(-60.),
            f.weight
        );
        let sheet = faults(s, &f, aim);
        let mark = Mark::Sounds(s.category, Box::new(f));
        return Ok(Heard { sheet, mark, text });
    }
    let (_, sheet, mark, text) = other(s, plain)?;
    Ok(Heard { sheet, mark, text })
}
/// Two instruments are compared within their category, everything else with
/// what is of the same device or of the same sort of chain.
fn between(a: (&Sound, &Heard), b: (&Sound, &Heard)) -> f64 {
    let same = matches!(a.1.mark, Mark::Sounds(..)) || a.0.sort == b.0.sort;
    if same {
        a.1.mark.apart(&b.1.mark)
    } else {
        f64::MAX
    }
}
/// Fails with everything that is not as it has to be: aims that are missed, and
/// two of one sort that are too much alike.
fn hold(sorts: &[&'static str]) {
    let all: Vec<_> = sorts.iter().map(|s| heard(s)).collect();
    let all: Vec<_> = all.iter().flat_map(|x| x.iter()).collect();
    assert!(!all.is_empty());
    let mut bad = vec![];
    for (i, (s, h)) in all.iter().enumerate() {
        let h = match h {
            Ok(h) => h,
            Err(e) => {
                bad.push(format!("{}: {e}", s.name));
                continue;
            }
        };
        if !h.sheet.wrong.is_empty() {
            bad.push(format!("{}: {}", s.name, h.sheet.wrong.join("; ")));
        }
        for (other, b) in &all[i + 1..] {
            let Ok(b) = b else { continue };
            let far = between((s, h), (other, b));
            if far < h.mark.least() {
                bad.push(format!("{} and {} are {far:.2} apart", s.name, other.name));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
/// The sorts that are measured and compared with each other.
const INSTRUMENTS: [&str; 9] = [
    "Polysynth",
    "Fm",
    "Phase",
    "Organ",
    "Wavetable",
    "Parts",
    "Sampler",
    "Drum",
    "Patch",
];
const OTHERS: [&str; 5] = ["Kit", "Effect", "Row", "Notes", "Modulator"];
fn group(s: &Sound) -> &'static str {
    match s.sort {
        Sort::Instrument(kind) => INSTRUMENTS
            .into_iter()
            .find(|n| *n == format!("{kind:?}"))
            .expect("an instrument without a test"),
        Sort::Patch(Role::Instrument) => "Patch",
        Sort::Kit => "Kit",
        Sort::Effect(_) | Sort::Patch(Role::Effect) => "Effect",
        Sort::Row => "Row",
        Sort::Notes | Sort::Patch(Role::Notes) => "Notes",
        Sort::Modulator(_) => "Modulator",
    }
}
macro_rules! held {
    ($($name:ident $sorts:expr,)*) => {$(
        #[test]
        #[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
        fn $name() {
            hold(&$sorts);
        }
    )*};
}
use instruments::Kind as I;
held! {
    sounds_of_the_polysynth_keep_to_their_aims ["Polysynth"],
    sounds_of_fm_keep_to_their_aims ["Fm"],
    sounds_of_phase_keep_to_their_aims ["Phase"],
    sounds_of_the_organ_keep_to_their_aims ["Organ"],
    sounds_of_the_wavetable_keep_to_their_aims ["Wavetable"],
    sounds_of_parts_keep_to_their_aims ["Parts"],
    sounds_of_the_sampler_keep_to_their_aims ["Sampler"],
    sounds_of_the_drum_keep_to_their_aims ["Drum"],
    sounds_of_patches_keep_to_their_aims ["Patch"],
    no_two_sounds_of_a_category_are_alike_over_all_instruments INSTRUMENTS,
    kits_keep_to_their_aims ["Kit"],
    effects_do_what_their_words_say ["Effect"],
    chains_do_what_their_words_say ["Row"],
    note_effects_do_what_their_words_say ["Notes"],
    modulators_do_what_their_words_say ["Modulator"],
}
/// How many there have to be at least, and in which categories.
#[test]
fn there_are_enough_of_every_sort_and_in_every_category() {
    let (mut of, mut names) = (BTreeMap::new(), BTreeMap::new());
    for item in factory::all() {
        let Origin::Factory(thing) = item.origin else {
            continue;
        };
        if thing.plain() {
            continue;
        }
        *of.entry(sort_of(thing)).or_insert(0) += 1;
        if let Some(old) = names.insert(item.about.name.to_lowercase(), item.id.clone()) {
            // Two that were there before have the same name.
            let old_ones = !old.is_empty() && !is_new(thing);
            assert!(old_ones, "{} and {old} have one name", item.id);
        }
    }
    println!("{of:?}");
    let count = |x: &str| of.get(x).copied().unwrap_or(0);
    let players = I::ALL.iter().filter(|k| **k != I::Drums);
    let players: Vec<usize> = players.map(|k| count(&format!("{k:?}"))).collect();
    assert!(players.iter().all(|n| *n >= 40), "{players:?}");
    assert!(players.iter().sum::<usize>() >= 500, "{players:?}");
    for (sort, least) in [
        ("Kits", 60),
        ("Patches", 150),
        ("Effects", 500),
        ("Chains", 80),
        ("Note chains", 80),
        ("Modulators", 60),
    ] {
        assert!(count(sort) >= least, "{sort}: {}", count(sort));
    }
    for a in AIMS {
        let n = all().iter().filter(|s| s.category == a.category).count();
        assert!(n >= 10, "{}: {n}", a.category);
        // What plays keys can make something of every category. The drum
        // instrument plays single strokes.
        for kind in I::ALL.iter().filter(|k| !matches!(k, I::Drums | I::Drum)) {
            let mut here = all().iter().filter(|s| s.category == a.category);
            let found = here.any(|s| s.sort == Sort::Instrument(*kind));
            assert!(found, "{} for {kind:?}", a.category);
        }
    }
}
fn is_new(t: factory::Thing) -> bool {
    matches!(t, factory::Thing::Sound(_))
}
fn sort_of(t: factory::Thing) -> String {
    use factory::Thing as T;
    match t {
        T::Instrument(I::Drums, _) => "Kits".into(),
        T::Instrument(kind, _) => format!("{kind:?}"),
        T::Module(..) => "Effects".into(),
        T::Row(_) => "Chains".into(),
        T::NoteRow(_) => "Note chains".into(),
        T::Patch(_) => "Patches".into(),
        T::Drum(_) => "Pads".into(),
        T::Modulator(_) => "Modulators".into(),
        T::Shape(_) => "Curves".into(),
        T::Table(_) => "Wavetables".into(),
        T::Rig(_) | T::Notes(_) => "Plain".into(),
        T::Sound(i) => match all()[i].sort {
            Sort::Instrument(kind) => format!("{kind:?}"),
            Sort::Kit => "Kits".into(),
            Sort::Effect(_) => "Effects".into(),
            Sort::Row => "Chains".into(),
            Sort::Notes => "Note chains".into(),
            Sort::Modulator(_) => "Modulators".into(),
            Sort::Patch(_) => "Patches".into(),
        },
    }
}
/// Loaded into an empty project, saved and opened again, each is what it was.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn each_goes_into_a_project_and_comes_back_to_the_byte() {
    let wrong = each(all().len(), |i| {
        let s = &all()[i];
        let once = || -> Result<()> {
            let dir = tempfile::tempdir()?;
            let (a, b) = (dir.path().join("a.tcs"), dir.path().join("b.tcs"));
            let project = stage(&rack(s)?, &keys(&[60], HARD, 0.5), 1.)?;
            project.save(&a, false)?;
            let back = Session::open(&a)?;
            back.save(&b, false)?;
            ensure!(std::fs::read(&a)? == std::fs::read(&b)?, "other bytes");
            ensure!(back.tracks.len() == project.tracks.len(), "no track");
            Ok(())
        };
        once().err().map(|e| format!("{}: {e:#}", s.name))
    });
    let wrong: Vec<String> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
/// What stood in the library before has tags and a line as well, and no line
/// speaks of something that is not there.
#[test]
fn what_was_there_before_is_described_too() {
    let mut said = older::all().keys().cloned().collect::<BTreeSet<_>>();
    let mut wrong = vec![];
    for i in factory::all() {
        use preset::Kind as K;
        // A curve and a wavetable show what they are as a picture.
        if matches!(i.what, What::Device | What::Preset(K::Shape | K::Table)) {
            continue;
        }
        let new = matches!(i.origin, Origin::Factory(factory::Thing::Sound(_)));
        if new == said.remove(&i.id) {
            wrong.push(format!("{} is described {} times", i.id, 2 * new as u8));
        }
        if i.about.tags.is_empty() || i.about.comment.is_empty() {
            wrong.push(format!("{} has no tags or no line", i.id));
        }
        if i.about.category.is_empty() {
            wrong.push(format!("{} has no category", i.id));
        }
    }
    wrong.extend(said.iter().map(|x| format!("{x} is not in the library")));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
/// Of an effect among them the words that can be measured are true. `WORDS=1`
/// prints which ones would be.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn what_is_said_of_the_effects_that_were_there_before_is_true() {
    let show = std::env::var_os("WORDS").is_some();
    let told = |t: &str| worth::kept(&Worth::default(), t).is_some();
    let effects: Vec<(factory::Thing, Item)> = factory::all()
        .into_iter()
        .filter_map(|i| match i.origin {
            Origin::Factory(t @ (factory::Thing::Module(..) | factory::Thing::Row(_))) => {
                Some((t, i))
            }
            Origin::Factory(t @ factory::Thing::Patch(n)) if modular::preset_is_effect(n) => {
                Some((t, i))
            }
            _ => None,
        })
        .filter(|(t, i)| show || !t.plain() || i.about.tags.iter().any(|t| told(t)))
        .collect();
    assert!(effects.len() > 130, "{}", effects.len());
    let found: Vec<Result<Vec<String>>> = each(effects.len(), |n| {
        let (thing, i) = &effects[n];
        let w = worth(thing.content()?.rack().context("no devices")?)?;
        let words = i.about.tags.iter();
        let words = words.filter_map(|t| Some((t, worth::kept(&w, t)?)));
        let mut wrong: Vec<_> = words
            .filter(|(_, (left, _))| *left < 0.)
            .map(|(word, (_, x))| format!("{} is not {word}: {x:.2}", i.id))
            .collect();
        // A tool for outside or for the eye can leave the sound out altogether.
        let owed = owed(&w).into_iter();
        let owed = owed.filter(|o| !thing.plain() && !i.about.tags.iter().any(|t| t == o || t == "tool"));
        wrong.extend(owed.map(|o| format!("{} is {o} and does not say so", i.id)));
        if show {
            let all = "brighter darker fuller thinner forward hollow wider narrower even punchy \
                       softer louder quieter tail echoes moving driven shifted";
            let all = all.split_whitespace();
            let all = all.filter_map(|x| Some((x, worth::kept(&w, x)?.0)));
            let all: Vec<_> = all.filter(|x| x.1 >= 0.3).collect();
            println!("WORDS {} | {all:.1?}", i.id);
        }
        Ok(wrong)
    });
    let mut wrong = vec![];
    for (f, (_, i)) in found.into_iter().zip(&effects) {
        match f {
            Ok(w) => wrong.extend(w),
            // A tone and a filter that whistles go on for ever, as they have to.
            // Nothing is promised of these.
            Err(_) if !i.about.tags.iter().any(|t| told(t)) => {}
            Err(e) => wrong.push(format!("{} cannot be measured: {e:#}", i.id)),
        }
    }
    assert!(show || wrong.is_empty(), "{}", wrong.join("\n"));
}
/// The library finds each of them by its category, by each of its tags and by a
/// word of what is said about it.
#[test]
fn the_library_finds_each_by_category_tag_and_a_word_of_its_line() {
    let mut items: Vec<Item> = factory::all();
    items.iter_mut().for_each(Item::settle);
    let c = Arc::new(Catalogue {
        items: items.iter().cloned().map(Arc::new).collect(),
        ..Catalogue::default()
    });
    let found = |filter: &Filter| -> BTreeSet<String> {
        let f = query::run(&c, filter, Order::ALL[0], &[]);
        (0..f.len())
            .filter_map(|i| Some(f.item(i)?.id.clone()))
            .collect()
    };
    let mut asked: BTreeMap<(Option<Facet>, String), BTreeSet<String>> = BTreeMap::new();
    let mut wrong = vec![];
    for (i, s) in all().iter().enumerate() {
        let item = &items[items.len() - all().len() + i];
        assert_eq!(item.about.name, s.name);
        let word = s.about.split(|c: char| !c.is_alphanumeric());
        let word = word.max_by_key(|w| w.len()).unwrap_or_default();
        let mut ask = vec![
            (None, word.to_string()),
            (Some(Facet::Category), item.about.category.clone()),
        ];
        ask.extend(s.tags.iter().map(|t| (Some(Facet::Tag), t.to_string())));
        for one in ask {
            if one.1.is_empty() {
                wrong.push(format!("{} has nothing for {:?}", s.name, one.0));
                continue;
            }
            let ids = asked.entry(one.clone()).or_insert_with(|| {
                let mut f = Filter::default();
                match one.0 {
                    None => f.text = one.1.clone(),
                    Some(facet) => f.toggle(facet, &one.1),
                }
                found(&f)
            });
            if !ids.contains(&item.id) {
                wrong.push(format!("{} is not found by {one:?}", s.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
