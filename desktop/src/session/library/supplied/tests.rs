// SPDX-License-Identifier: GPL-3.0-or-later
//! Every sound is measured and held to the aims of its category.
//!
//! Whoever makes or changes one lets this say what it is like, without a new
//! build for each change of the texts:
//!
//! ```text
//! SUPPLIED=/path/to/supplied/text ONLY=polysynth cargo test --release what_the_sounds_are_like -- --ignored --nocapture
//! ```
use super::{aims::*, measure::*, worth::*, *};
use crate::audio::automation::Param;
use std::{
    fmt::Write as _,
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Mutex,
    },
};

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
/// Calls a function for each of so many things on all cores, and gives back
/// what came of it in their order.
fn each<T: Send>(n: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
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
    f.cost = took.as_secs_f64() / (pcm.len() as f64 / 96_000.);
    f.rest = rest(&pcm)? - HELD;
    let env = envelope(&pcm);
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
    let pics = pictures(&pcm[..(HELD * 96_000.) as usize]);
    f.weight = weight(&mean(&pics));
    f.motion = motion(&pics[12..]);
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
fn faults(f: &Found, a: &Aim) -> Vec<String> {
    let mut out = vec![];
    let mut want = |ok: bool, what: String| {
        if !ok {
            out.push(what);
        }
    };
    let inside = |x: f64, s: Span| (s.0..=s.1).contains(&x);
    // What is over at once is as loud as its peak lets it be.
    let brief = a.category == "Percussion" && f.peak > BRIEF && f.loud < a.loud.0;
    want(
        brief || inside(f.loud, a.loud),
        format!("loud {:.1}", f.loud),
    );
    want(f.peak <= -ROOM, format!("peak {:.1}", f.peak));
    if let Some((cents, own)) = a.tuned {
        for i in 0..3 {
            want(
                f.cents[i].abs() <= cents,
                format!("cents{i} {:.0}", f.cents[i]),
            );
            want(f.own[i] >= own, format!("own{i} {:.2}", f.own[i]));
        }
    }
    want(inside(f.rise, a.rise), format!("rise {:.0}", f.rise));
    want(inside(f.fall, a.fall), format!("fall {:.1}", f.fall));
    want(inside(f.ring, a.ring), format!("ring {:.0}", f.ring));
    want(inside(f.end, a.end), format!("end {:.0}", f.end));
    want(
        inside(f.weight, a.weight),
        format!("weight {:.0}", f.weight),
    );
    want(f.lost <= a.mono, format!("mono {:.1}", f.lost));
    want(f.struck >= STRUCK, format!("velocity {:.1}", f.struck));
    let felt = f.touched.iter().filter(|x| **x >= TOUCHED).count();
    want(felt >= 2, format!("touched {:.1?}", f.touched));
    want(f.knobs.len() == 8, format!("{} controls", f.knobs.len()));
    for (name, turned, quiet, peak) in &f.knobs {
        want(*turned >= TURNED, format!("[{name}] turned {turned:.1}"));
        want(*quiet >= SILENT, format!("[{name}] silent {quiet:.0}"));
        want(*peak <= -ROOM, format!("[{name}] peak {peak:.1}"));
    }
    want(f.rest <= REST, format!("rest {:.1}", f.rest));
    want(f.cost <= COST, format!("cost {:.3}", f.cost));
    out
}
/// How far two sounds of one category are apart. One is what is heard as
/// another sound at once: three decibels in every third of an octave, or an
/// attack or end three times as long, or some of each.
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

/// The instruments that were there before, as if they stood in a text.
fn first() -> Vec<Sound> {
    let all = factory::all().into_iter();
    let all = all.filter_map(|i| match i.origin {
        Origin::Factory(factory::Thing::Instrument(kind, Some(n))) => Some((i, kind, n)),
        _ => None,
    });
    let word = |x: String| -> &'static str { Box::leak(x.into_boxed_str()) };
    all.map(|(i, kind, _)| Sound {
        sort: Sort::Instrument(kind),
        name: word(format!("first: {}", i.about.name)),
        category: match i.about.category.as_str() {
            "" | "Electronic" => "Texture",
            _ => word(i.about.category.clone()),
        },
        tags: vec![],
        about: "",
        lines: vec![word(i.id.clone())],
    })
    .collect()
}
#[test]
#[ignore = "writes every setting that there is, for whoever makes sounds"]
fn what_can_be_set() {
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
    std::fs::write(std::env::var("SETTINGS").unwrap(), text).unwrap();
}

#[test]
#[ignore = "tells whoever makes sounds what they are like"]
fn what_the_sounds_are_like() {
    let only = std::env::var("ONLY").unwrap_or_default();
    let named = |s: &Sound| matches!(s.sort, Sort::Instrument(_)) && wanted(s, &only);
    let old = first();
    let old = old.iter().filter(|_| std::env::var_os("FIRST").is_some());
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
                "{} [{}] loud {:.1} peak {:.1} cents {:?} own {:.2?} rise {:.0} fall {:.1} ring {:.0} end {:.0} weight {:.0} move {:.1} wide {:.0}/{:.1} vel {:.1} touch {:.1?} rest {:.1} cost {:.3}\n    WRONG {}",
                s.name, s.category, f.loud, f.peak, f.cents, f.own, f.rise, f.fall, f.ring, f.end, f.weight,
                f.motion, f.wide, f.lost, f.struck, f.touched, f.rest, f.cost,
                faults(f, a).join("; "),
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
    let only = std::env::var("ONLY").unwrap_or_default();
    let chosen: Vec<&Sound> = all().iter().filter(|s| wanted(s, &only)).collect();
    let begun = std::time::Instant::now();
    let plain = counted(&played(&notefx_plain()).unwrap());
    let found = each(chosen.len(), |i| other(chosen[i], &plain));
    let mut near = vec![];
    for (s, f) in chosen.iter().zip(&found) {
        match f {
            Err(e) => println!("{}: BROKEN {e:#}", s.name),
            Ok((text, wrong, _)) => println!("{} {text}\n    WRONG {}", s.name, wrong.join("; ")),
        }
    }
    for i in 0..chosen.len() {
        for j in i + 1..chosen.len() {
            let (Ok((_, _, a)), Ok((_, _, b))) = (&found[i], &found[j]) else {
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
            _ => f64::MAX,
        }
    }
    fn least(&self) -> f64 {
        match self {
            Mark::Shape(_, least) => *least,
            Mark::Moves(_) => 0.1,
        }
    }
}
/// What is found of something that is no instrument, what is wrong with it, and
/// what it is compared by.
fn other(s: &Sound, plain: &Notes) -> Result<(String, Vec<String>, Mark)> {
    let rack = rack(s)?;
    Ok(match s.sort {
        Sort::Effect(_) | Sort::Row => {
            let mut w = worth(&rack.sound)?;
            let wrong = worth::judged(s, &w);
            let mark = Mark::Shape(std::mem::take(&mut w.shape), 0.5);
            (format!("{w:.2?}"), wrong, mark)
        }
        Sort::Notes => {
            let mut n = counted(&played(&rack.notes)?);
            let wrong = noted(s, plain, &n);
            let mark = Mark::Shape(std::mem::take(&mut n.shape), 0.1);
            (format!("{n:.2?}"), wrong, mark)
        }
        Sort::Modulator(_) => {
            let m = moved(&rack)?;
            (format!("{:.2?}", moves(&m)), led(s, &m), Mark::Moves(m))
        }
        Sort::Kit => {
            let mut k = kitted(&rack)?;
            let wrong = beaten(s, &k);
            let mark = Mark::Shape(std::mem::take(&mut k.shape), 2.);
            (format!("{k:.1?}"), wrong, mark)
        }
        Sort::Instrument(_) => bail!("an instrument"),
    })
}
