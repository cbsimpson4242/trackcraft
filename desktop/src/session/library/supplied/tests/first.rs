// SPDX-License-Identifier: GPL-3.0-or-later
//! What is said about the sounds that the library had before, beside what they
//! are. Nothing that is said there may be made up from a name alone.
use super::*;
use preset::rack::Voice;

/// Every setting that is not where it usually stands, in words.
fn told(rack: &Rack) -> Vec<String> {
    let mut out = vec![];
    let devices = |all: &[sound::Module], out: &mut Vec<String>| {
        for m in all {
            let plain = sound::Module::new(m.kind);
            let each = m.kind.specs().iter().enumerate();
            let each = each.filter(|(i, _)| m.params[*i] != plain.params[*i]);
            let each = each.map(|(i, s)| format!("{} {}", s.name, s.show(m.params[i])));
            let each: Vec<_> = each.collect();
            out.push(format!("{}: {}", m.kind.name(), each.join(", ")));
        }
    };
    devices(&rack.sound.modules, &mut out);
    let voice = match (&rack.voice, &rack.pad) {
        (Some(Voice::Collected(p, _)), _) => Some(p),
        (_, Some((p, _))) => Some(p),
        _ => None,
    };
    if let Some(p) = voice {
        let plain = instruments::Patch::new(p.kind);
        let l = p.kind.layout();
        let each = (0..l.len()).filter(|i| p.at(*i) != plain.at(*i));
        let each = each.map(|i| format!("{} {}", l.id(i), l.param(i).show(p.at(i))));
        out.push(each.collect::<Vec<_>>().join(", "));
    }
    for d in &rack.notes.0 {
        if let Some(p) = &d.patch {
            out.extend(wired(p.patch()));
            continue;
        }
        let specs = d.kind.specs().iter().enumerate();
        let each = specs.map(|(i, s)| format!("{} {}", s.name, s.show(d.get(i))));
        let each: Vec<_> = each.collect();
        out.push(format!("{}: {} {:?}", d.kind.name(), each.join(", "), d.steps.len()));
    }
    if !rack.modular.nodes.is_empty() {
        out.extend(wired(&rack.modular));
    }
    out
}
fn wired(p: &modular::Patch) -> Vec<String> {
    let mut out = vec![format!(
        "{} voices, glide {}, stack {}, detune {}",
        p.voices, p.glide_ms, p.stack, p.detune
    )];
    for n in &p.nodes {
        let plain = modular::Node::new(n.kind);
        let each = n.kind.info().params.iter().enumerate();
        let each = each.filter(|(i, _)| n.params[*i] != plain.params[*i]);
        let each = each.map(|(i, s)| format!("{} {}", s.name, s.show(n.params[i])));
        let each: Vec<_> = each.collect();
        out.push(format!("{} {} {}: {}", n.id, n.kind.name(), n.name, each.join(", ")));
    }
    for c in &p.cables {
        let (a, b) = (&p.nodes[c.from as usize], &p.nodes[c.to as usize]);
        let (x, y) = (a.kind.info().outs, b.kind.info().ins);
        out.push(format!(
            "{} {}.{} > {} {}.{} {}",
            a.id, a.kind.name(), x[c.output as usize].name, b.id, b.kind.name(), y[c.input as usize].name, c.amount
        ));
    }
    out
}
#[test]
#[ignore = "prints settings beside lines, for whoever checks or writes the lines"]
fn what_the_first_ones_are_set_to() {
    for i in factory::all() {
        let Origin::Factory(thing) = i.origin else {
            continue;
        };
        if is_new(thing) {
            continue;
        }
        let content = thing.content();
        let Some(rack) = content.as_ref().ok().and_then(|c| c.rack()) else {
            continue;
        };
        println!("FIRST {} | {:?} | {}", i.id, i.about.tags, i.about.comment);
        for line in told(rack) {
            println!("    {line}");
        }
    }
}
/// Each patch that was there before says on its canvas how it works, and is else
/// what it always was.
#[test]
fn the_first_patches_say_how_they_work() {
    let text = include_str!("../text/first-patches.txt");
    let named = text.lines().filter_map(|l| l.split_once(" | ")).map(|l| l.0);
    let named: Vec<&str> = named.collect();
    assert_eq!(named, modular::PRESETS);
    for (i, name) in modular::PRESETS.iter().enumerate() {
        let content = factory::Thing::Patch(i).content().unwrap();
        let rack = content.rack().unwrap();
        let notes = rack.notes.0.first().and_then(|d| d.patch.as_ref());
        let mut p = notes.map_or(&rack.modular, |n| n.patch()).clone();
        assert_eq!(p.remarks[0].text, *name);
        let said: usize = p.remarks[1..].iter().map(|r| r.text.len()).sum();
        assert!(said > 60, "{name}");
        p.check().unwrap();
        p.remarks.clear();
        let was = modular::Patch::preset(i);
        let json = |p: &modular::Patch| serde_json::to_string(p).unwrap();
        assert_eq!(json(&p), json(&was), "{name}");
    }
}
/// What was there before is called dark or bright, still or moving as what came
/// later is. `WORDS=1` prints what would be true.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn what_is_said_of_the_first_sounds_is_true() {
    use factory::Thing as T;
    let all: Vec<(T, Item)> = factory::all()
        .into_iter()
        .filter_map(|i| match i.origin {
            Origin::Factory(t @ (T::Instrument(_, Some(_)) | T::Drum(_))) => Some((t, i)),
            Origin::Factory(t @ T::Patch(n))
                if !modular::preset_is_notes(n) && !modular::preset_is_effect(n) =>
            {
                Some((t, i))
            }
            _ => None,
        })
        .collect();
    assert!(all.len() > 120, "{}", all.len());
    let found = each(all.len(), |n| -> Result<Vec<String>> {
        let (thing, i) = &all[n];
        let mut rack = thing.content()?.rack().context("no devices")?.clone();
        let mut out = Sheet::default();
        let words = if let T::Instrument(I::Drums, _) = thing {
            let k = kitted(&rack)?;
            let rings = ["dry", "ringing"][usize::from(k.ring >= KIT_RINGS)];
            let told = i.about.tags.iter().any(|t| t == rings || t == "roomy" && rings != "dry");
            out.want(told, format!("it is {rings}"));
            [brightness(k.weight, KIT_BRIGHT), rings]
        } else {
            let drum = matches!(thing, T::Drum(_) | T::Instrument(I::Drum, _));
            let other = ["Texture", "Percussion"][usize::from(drum)];
            let aim = aim(&i.about.category).or(aim(other)).unwrap();
            let mut key = aim.keys[1];
            if let Some((pad, samples)) = rack.pad.take() {
                key = pad.key_of(0);
                rack.voice = Some(Voice::Collected(pad, samples));
            }
            let f = first_look(&rack, key)?;
            let moves = movement(f.stirs, f.fall, f.ring);
            says(&mut out, &tags(i), &MOVEMENT, moves);
            [brightness(f.weight, aim.bright), moves]
        };
        says(&mut out, &tags(i), &BRIGHTNESS, words[0]);
        if std::env::var_os("WORDS").is_some() {
            println!("WORDS {} | {} {}", i.id, words[0], words[1]);
            return Ok(vec![]);
        }
        Ok(out.wrong.iter().map(|w| format!("{}: {w}", i.id)).collect())
    });
    let mut wrong = vec![];
    for (f, (_, i)) in found.into_iter().zip(&all) {
        match f {
            Ok(w) => wrong.extend(w),
            Err(e) => wrong.push(format!("{} cannot be measured: {e:#}", i.id)),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
fn tags(i: &Item) -> Vec<&str> {
    i.about.tags.iter().map(String::as_str).collect()
}
/// What one note that is held tells of a sound.
fn first_look(rack: &Rack, key: u8) -> Result<Found> {
    let mut f = Found::default();
    let all = HELD + 0.5;
    let (pcm, _) = hear(&stage(rack, &keys(&[key], HARD, HELD), all)?, all, all)?;
    f.held(&pcm);
    Ok(f)
}
/// What those that were there before miss of the aims that were written after
/// them. They keep their bits, so nothing is done about it; it is written down,
/// and no other one may come to it. What they cost is left out, as it is not the
/// same twice. `MISSES=/path/to/older-misses.txt` writes the list again.
#[test]
#[cfg_attr(debug_assertions, ignore = "takes minutes unless optimized")]
fn what_was_there_before_misses_only_what_is_written_down() {
    let plain = counted(&played(&notefx_plain()).unwrap());
    let found = each(first().len(), |i| {
        let missed = match look(&first()[i], &plain) {
            Ok(h) => h.sheet.wrong.iter().map(|w| label(w)).collect(),
            Err(e) => BTreeSet::from([label(&format!("{e:#}"))]),
        };
        // What its words say is held by the tests above.
        let other = ["cost", "promises", "is "];
        let other = |m: &String| other.iter().any(|o| m.starts_with(o));
        let missed: Vec<String> = missed.into_iter().filter(|m| !other(m)).collect();
        (!missed.is_empty()).then(|| format!("{} | {}", first()[i].lines[0], missed.join(", ")))
    });
    let found: Vec<String> = found.into_iter().flatten().collect();
    if let Some(path) = std::env::var_os("MISSES") {
        std::fs::write(path, format!("{MISSES_HEAD}{}\n", found.join("\n"))).unwrap();
        return;
    }
    let lines = text("older-misses", MISSES).lines().filter(|l| !l.starts_with('#'));
    let known: BTreeSet<&str> = lines.collect();
    let now: BTreeSet<&str> = found.iter().map(String::as_str).collect();
    let other: Vec<_> = known.symmetric_difference(&now).collect();
    assert!(other.is_empty(), "{other:#?}");
}
const MISSES: &str = include_str!("../text/older-misses.txt");
const MISSES_HEAD: &str = "\
# What the sounds that the library had first miss of the aims in aims.rs and
# worth.rs, which were written after them. They keep their bits, so this list
# only says it. A test holds that nothing else comes to it.
";
/// What is missed, without the numbers.
fn label(wrong: &str) -> String {
    let wrong = match wrong.split_once("] ") {
        Some((name, rest)) if name.starts_with('[') => rest,
        _ => wrong,
    };
    let mut words = wrong.split_whitespace();
    let first = words.next().unwrap_or_default().trim_end_matches(|c: char| c.is_ascii_digit());
    match first {
        "" => words.next().unwrap_or_default().into(),
        "nothing" | "promises" | "it" | "does" | "is" => wrong.split(':').next().unwrap().into(),
        _ => first.into(),
    }
}
