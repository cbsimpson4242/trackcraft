// SPDX-License-Identifier: GPL-3.0-or-later
//! Every entry of every table has its text, and every text belongs to an
//! entry. Whoever adds a device, module, page or command is told here what is
//! still to be written, and where.
use super::{
    article::{action_of, english, home, named, setting_row, thing},
    text::{fits, parse, spans, Kind as Mark, Line, Span, Topic},
    things::Thing,
    *,
};
use crate::{
    audio::{
        automation::{knob_scale, list, Knob, Owner},
        instruments,
        io::Jack,
        modular, modulation, sound,
    },
    session::{notefx, Fx},
    studio::{
        commands::{registry, Context, Run},
        controls::{self, Sheet},
    },
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Topics that are still to be written, by id. Nothing is missing now. An
/// entry here has to be named in the notes of the release.
const MISSING: &[&str] = &[];

/// Fails with all that is wrong, not only the first.
#[track_caller]
fn none(what: &str, bad: Vec<String>) {
    let count = bad.len();
    assert!(bad.is_empty(), "{count} {what}:\n  {}", bad.join("\n  "));
}
/// Every set of controls and every set of keys there is.
fn sheets() -> Vec<Sheet> {
    let mut all = vec![];
    for c in controls::all() {
        if !all.contains(&c.sheet) {
            all.push(c.sheet);
        }
    }
    all
}
fn contexts() -> Vec<Context> {
    let mut all = vec![];
    for c in &registry().list {
        if !all.contains(&c.context) {
            all.push(c.context);
        }
    }
    all
}
/// Topics that the code speaks of by name.
fn spoken() -> BTreeSet<String> {
    let sources = [include_str!("focus.rs"), include_str!("pages.rs")];
    let mut all = BTreeSet::new();
    for word in sources.iter().flat_map(|s| s.split('"')) {
        let start = ["page.", "panel.", "guide."];
        let plain = |c: char| c.is_ascii_lowercase() || "-.".contains(c);
        // Some actions begin the same way.
        let action = registry().find(word).is_some();
        if start.iter().any(|s| word.starts_with(s)) && word.chars().all(plain) && !action {
            all.insert(word.to_string());
        }
    }
    all
}
/// Everything written in a topic, with the block it comes from.
fn texts(t: &Topic) -> Vec<&str> {
    let title = t.title.as_deref().into_iter();
    title.chain(t.words()).filter(|w| !w.is_empty()).collect()
}
fn blocks() -> impl Iterator<Item = &'static Topic> {
    english().topics().chain(english().shared().map(|s| s.1))
}

#[test]
fn the_files_can_be_read_to_the_last_line() {
    none("lines not understood", english().bad.clone());
    let mut bad = vec![];
    for t in blocks() {
        if t.area.is_empty() {
            bad.push(format!("{} is in no area", t.id));
        }
        for text in texts(t) {
            // Marks in the middle of a line are a slip.
            let slip = text.contains("  ") || text.contains(" ,") || text.contains("..");
            let open = text.matches('[').count() != text.matches(']').count();
            if slip || open || text.contains('\t') {
                bad.push(format!("{}: {text}", t.id));
            }
        }
    }
    none("slips", bad);
}

#[test]
fn every_thing_page_and_set_of_keys_has_a_topic() {
    let mut want: BTreeSet<String> = Thing::all().into_iter().map(Thing::id).collect();
    assert_eq!(want.len(), Thing::all().len(), "two things share a topic");
    want.extend(sheets().into_iter().map(|s| pages::of_sheet(s).to_string()));
    want.extend(
        contexts()
            .into_iter()
            .map(|c| pages::of_context(c).to_string()),
    );
    want.extend(pages::WAYS.iter().map(|w| w.0.to_string()));
    want.extend(tour::topics().map(String::from));
    want.extend(spoken());
    want.insert("words".into());
    let have: BTreeSet<String> = english().topics().map(|t| t.id.clone()).collect();
    let open: BTreeSet<String> = MISSING.iter().map(|m| m.to_string()).collect();
    let missing = want.difference(&have).filter(|t| !open.contains(*t));
    none("topics missing", missing.cloned().collect());
    none(
        "topics no longer missing",
        open.intersection(&have).cloned().collect(),
    );
    // What is gone from the program goes from the help. General guides belong
    // to nothing, but have to be reached from somewhere.
    let mut linked: BTreeSet<String> = BTreeSet::new();
    for t in english().topics() {
        linked.extend(t.see.iter().cloned());
        for (_, p) in Texts::default().article(&Place::topic(&t.id)).pieces {
            linked.extend(p.links());
        }
    }
    let left = have
        .difference(&want)
        .filter(|t| !(t.starts_with("guide.") && linked.contains(*t)));
    none("topics about nothing", left.cloned().collect());
}

#[test]
fn every_setting_and_port_is_told_and_no_text_is_left_over() {
    let book = english();
    let (mut bad, mut used) = (vec![], BTreeSet::new());
    for thing in Thing::all() {
        let id = thing.id();
        let Some(t) = book.topic(&id) else { continue };
        for f in thing.facts() {
            let own = t.row(f.mark, f.group.as_deref(), &f.name);
            used.extend(own.map(|i| (id.clone(), i)));
            match book.about(t, f.mark, f.group.as_deref(), &f.name) {
                Some((b, i)) => {
                    used.insert((b.id.clone(), i));
                    if b.rows[i].text.chars().count() < 15 {
                        bad.push(format!("{id}: \"{}\" says next to nothing", f.name));
                    }
                }
                None => bad.push(format!("{id}: {:?} \"{}\" is not told", f.mark, f.name)),
            }
        }
    }
    for t in blocks().filter(|t| t.id != "words") {
        for (i, r) in t.rows.iter().enumerate() {
            if !used.contains(&(t.id.clone(), i)) {
                bad.push(format!("{}: {:?} is in no table", t.id, r.names));
            }
        }
    }
    // A name in a row with others must fit something, too.
    for t in blocks().filter(|t| t.id != "words") {
        let shared = t.id.strip_prefix("shared.");
        let whose: Vec<Thing> = match shared {
            None => thing(&t.id).into_iter().collect(),
            Some(_) => {
                let has = |x: &Thing| {
                    let own = book.topic(&x.id());
                    own.is_some_and(|o| book.blocks(o).any(|b| b.id == t.id))
                };
                Thing::all().into_iter().filter(has).collect()
            }
        };
        if shared.is_some() && whose.is_empty() {
            bad.push(format!("{} is used by nothing", t.id));
        }
        let facts: Vec<_> = whose.iter().flat_map(|x| x.facts()).collect();
        for r in &t.rows {
            for n in &r.names {
                // A sharp in the name of a note is written as it is.
                let named = |f: &things::Fact| *n == f.name || fits(n, &f.name);
                let fits = |f: &things::Fact| f.mark == r.kind && named(f);
                if !facts.iter().any(fits) {
                    bad.push(format!("{}: \"{n}\" is in no table", t.id));
                }
            }
        }
        for s in &t.share {
            if !book.shared().any(|b| b.0 == s) {
                bad.push(format!("{} shares {s}, which is nowhere", t.id));
            }
        }
    }
    none("settings and ports", bad);
}

#[test]
fn every_command_belongs_to_a_topic_and_every_name_leads_somewhere() {
    let mut bad = vec![];
    for (i, c) in registry().list.iter().enumerate() {
        let place = focus::of_command(i);
        if home(i).is_none() && !matches!(c.run, Run::Mover(_)) {
            bad.push(format!("no topic has a line \"! {}\"", c.id));
        } else if english().topic(&place.topic).is_none() {
            bad.push(format!("{} leads to {}", c.id, place.topic));
        }
    }
    let known = |id: &str| english().topic(id).is_some();
    for t in blocks() {
        for id in t.see.iter().filter(|id| !known(id) || **id == t.id) {
            bad.push(format!("{} says to see {id}", t.id));
        }
        for text in texts(t) {
            for s in spans(text) {
                match s {
                    Span::Link(id, words) if !known(&id) || words.is_empty() => {
                        bad.push(format!("{} links to {id}", t.id));
                    }
                    Span::Key(id) if registry().find(&id).is_none() => {
                        bad.push(format!("{} has a key of {id}", t.id));
                    }
                    _ => {}
                }
            }
        }
        for line in &t.lines {
            let Line::Commands { ids, .. } = line else {
                continue;
            };
            for id in ids {
                if named(std::slice::from_ref(id)).is_empty() {
                    bad.push(format!("{} has a line for {id}", t.id));
                }
            }
        }
    }
    none("commands and links", bad);
}

/// Controls of tool pages are told on their page, or with the device,
/// instrument or modulator that they set.
#[test]
fn every_control_is_told_where_the_panel_looks_for_it() {
    let facts = |of: fn(Thing) -> bool| -> Vec<(Option<String>, String)> {
        let all = Thing::all().into_iter().filter(|t| of(*t));
        all.flat_map(|t| t.facts())
            .map(|f| (f.group, f.name))
            .collect()
    };
    let devices = facts(|t| matches!(t, Thing::Device(_)));
    let movers = facts(|t| matches!(t, Thing::Modulator(_)));
    let players = facts(|t| {
        let own = matches!(t, Thing::Instrument(_) | Thing::Pad(_) | Thing::Voice(_));
        own
    });
    let holders = facts(|t| matches!(t, Thing::Container(_)));
    let mut bad = vec![];
    for c in controls::all() {
        if let Some(topic) = pages::of_control(&c) {
            let a = Texts::default().article(&Place::topic(topic));
            let mine = a.pieces.iter().find(|p| p.0.as_deref() == Some(&c.id()));
            let told = match mine {
                Some((_, Piece::Control { control, at })) => {
                    !control.about().is_empty()
                        || at.is_some_and(|i| !registry().list[i].about.is_empty())
                }
                _ => false,
            };
            if !told {
                bad.push(format!("{topic} does not have {} \"{}\"", c.group, c.label));
            }
            continue;
        }
        let of = match c.sheet {
            Sheet::Sound => &devices,
            Sheet::Modulators => &movers,
            Sheet::Container => &holders,
            _ => &players,
        };
        let has = |(group, name): &(Option<String>, String)| {
            let pad = c.group.starts_with("Pad ") && group.as_deref() == Some("Pad 1");
            let near = pad || group.as_deref().is_none_or(|g| g == c.group);
            name == c.label && near
        };
        // A row for all others stands for no setting of its own.
        if c.named() && !of.iter().any(has) {
            bad.push(format!(
                "{:?}: {} \"{}\" belongs to nothing",
                c.sheet, c.group, c.label
            ));
        }
    }
    none("controls", bad);
}

#[test]
fn no_topic_is_short_or_says_what_another_says() {
    let mut bad = vec![];
    let mut seen: HashMap<String, String> = HashMap::new();
    for t in blocks().filter(|t| t.id != "words") {
        let shared = t.id.starts_with("shared.");
        let text = |l: &Line| match l {
            Line::Text(x) | Line::Item(x) | Line::Picture(_, x) => Some(x.clone()),
            _ => None,
        };
        let body: Vec<String> = t.lines.iter().filter_map(text).collect();
        let letters: usize = body.iter().map(|x| x.chars().count()).sum();
        if !shared && letters < 90 {
            bad.push(format!("{} has only {letters} letters", t.id));
        }
        for x in body {
            if let Some(other) = seen.insert(x.clone(), t.id.clone()) {
                bad.push(format!("{} and {other} both say: {x}", t.id));
            }
        }
        let low = texts(t).join(" ").to_lowercase();
        for word in [
            "todo",
            "tbd",
            "fixme",
            "lorem",
            "xxx",
            "placeholder",
            "coming soon",
        ] {
            if low.split(|c: char| !c.is_alphanumeric()).any(|w| w == word) {
                bad.push(format!("{} has the word {word}", t.id));
            }
        }
        // Different settings are listed together or told apart.
        let mut rows: HashMap<&str, usize> = HashMap::new();
        for (i, r) in t.rows.iter().enumerate().filter(|r| !r.1.text.is_empty()) {
            if let Some(k) = rows.insert(&r.text, i) {
                let other = &t.rows[k].names;
                if other.iter().any(|n| r.names.contains(n)) {
                    // One name in two groups, or going in and out.
                    continue;
                }
                bad.push(format!(
                    "{}: {other:?} and {:?} say the same",
                    t.id, r.names
                ));
            }
        }
    }
    // Titles, too, as the contents would have the same line twice.
    let mut titles: BTreeMap<(String, String), String> = BTreeMap::new();
    for t in search::topics(&Texts::default()) {
        let title = Texts::default().title(&t.id);
        if title == t.id || title.is_empty() {
            bad.push(format!("{} has no title", t.id));
        }
        if let Some(other) = titles.insert((t.area.clone(), title), t.id.clone()) {
            bad.push(format!("{} and {other} have the same title", t.id));
        }
    }
    none("texts", bad);
}

/// Across all topics, one sentence speaks of one name only.
#[test]
fn settings_with_different_names_have_different_texts() {
    let mut seen: HashMap<(Mark, &str), (&str, &Vec<String>)> = HashMap::new();
    let mut bad = vec![];
    for t in blocks().filter(|t| t.id != "words") {
        for r in t.rows.iter().filter(|r| !r.text.is_empty()) {
            let known = seen.insert((r.kind, &r.text), (&t.id, &r.names));
            if let Some((other, names)) = known.filter(|k| !k.1.iter().any(|n| r.names.contains(n)))
            {
                bad.push(format!(
                    "{} {:?} and {other} {names:?}: {}",
                    t.id, r.names, r.text
                ));
            }
        }
    }
    none("texts for two things", bad);
}

/// The words for a range, put together here straight from the tables.
fn told(low: &str, high: &str, normal: &str, names: &[String], fixed: bool) -> String {
    let mut text = match names {
        [] => format!("{low} to {high}"),
        all if all.len() > 24 => {
            let (first, last) = (&all[0], &all[all.len() - 1]);
            format!("{} choices, from {first} to {last}", all.len())
        }
        all => format!("One of {}", all.join(", ")),
    };
    text += &format!(". Normally {normal}");
    if fixed {
        text += ". The device starts anew when this changes";
    }
    text
}
#[test]
fn every_range_and_unit_on_show_is_the_one_in_the_table() {
    let texts = Texts::default();
    let mut count = 0;
    let mut check = |thing: Thing, want: Vec<(String, String)>| {
        let a = texts.article(&Place::topic(thing.id()));
        let shown: Vec<(String, String)> = a
            .pieces
            .iter()
            .filter_map(|(row, p)| match p {
                Piece::Setting { range, .. } if !range.is_empty() => {
                    Some((row.clone().unwrap_or_default(), range.clone()))
                }
                _ => None,
            })
            .collect();
        count += want.len();
        assert_eq!(shown, want, "{}", thing.id());
    };
    let words = |all: &[&str]| all.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let of_sound = |specs: &[sound::Spec]| -> Vec<(String, String)> {
        let one = |s: &sound::Spec| {
            let names = match s.unit {
                sound::Unit::Choice(all) => words(all),
                sound::Unit::Switch => vec![s.show(0.), s.show(1.)],
                sound::Unit::Jack => {
                    let one = (0..64).map(|n| Some(Jack::Mono(n)));
                    let two = (0..63).map(|n| Some(Jack::Pair(n)));
                    let all = std::iter::once(None).chain(one).chain(two);
                    // A voltage goes to one channel only.
                    let all = all.take(s.max as usize + 1);
                    all.map(|j| j.map_or("None".into(), Jack::label)).collect()
                }
                _ => vec![],
            };
            let ends = [s.min, s.max, s.default].map(|v| s.show(v));
            let text = told(&ends[0], &ends[1], &ends[2], &names, s.fixed);
            (setting_row(None, s.name), text)
        };
        specs.iter().map(one).collect()
    };
    for k in sound::Kind::ALL {
        check(Thing::Device(k), of_sound(k.specs()));
    }
    for k in modulation::Kind::ALL {
        check(Thing::Modulator(k), of_sound(k.specs()));
    }
    // The inserts have their ranges where their curves have them.
    for fx in [Fx::Filter, Fx::Drive, Fx::Delay] {
        let a = texts.article(&Place::topic(Thing::Insert(fx).id()));
        let mut rows = 0;
        for knob in [Knob::Amount, Knob::Feedback, Knob::Mix] {
            let Some((name, scale)) = knob_scale(fx, knob) else {
                continue;
            };
            let row = setting_row(None, name);
            let piece = a.pieces.iter().find(|p| p.0.as_deref() == Some(&*row));
            let Some((_, Piece::Setting { range, .. })) = piece else {
                panic!("{fx:?} {name}");
            };
            let ends = format!("{} to {}. Normally ", scale.show(0.), scale.show(1.));
            assert!(range.starts_with(&ends), "{fx:?} {name}: {range}");
            rows += 1;
        }
        assert!(rows > 0, "{fx:?}");
    }
    for k in modular::Kind::ALL.iter() {
        let one = |(i, s): (usize, &modular::Spec)| {
            let names = match s.unit {
                modular::Unit::Choice(all) => words(all),
                _ => vec![],
            };
            let ends = [s.min, s.max, s.default].map(|v| s.show(v));
            let text = told(&ends[0], &ends[1], &ends[2], &names, k.settled(i));
            (setting_row(None, s.name), text)
        };
        check(
            Thing::Module(*k),
            k.info().params.iter().enumerate().map(one).collect(),
        );
    }
    for k in notefx::Kind::ALL {
        let a = texts.article(&Place::topic(Thing::NoteFx(k).id()));
        for s in k.specs() {
            let row = setting_row(None, s.name);
            let piece = a.pieces.iter().find(|p| p.0.as_deref() == Some(&*row));
            let Some((_, Piece::Setting { range, .. })) = piece else {
                panic!("{k:?} {}", s.name);
            };
            // A choice is told by all its names, anything else by its ends.
            let every: Vec<_> = (s.min..=s.max).map(|v| s.show(v)).collect();
            let one = range.starts_with("One of ") && every.iter().all(|n| range.contains(n));
            let ends = range.starts_with(&format!("{} to {}. ", s.show(s.min), s.show(s.max)));
            let normal = range.ends_with(&format!("Normally {}", s.show(s.default)));
            assert!(
                (one || ends || every.len() > 24) && normal,
                "{k:?} {}: {range}",
                s.name
            );
            count += 1;
        }
    }
    for k in instruments::Kind::ALL {
        let a = texts.article(&Place::topic(Thing::Instrument(k).id()));
        let layout = k.layout();
        let mut rows = 0;
        for i in 0..layout.len() {
            let (p, row) = (
                layout.param(i),
                setting_row(Some(layout.title(i)), layout.param(i).name),
            );
            let piece = a.pieces.iter().find(|p| p.0.as_deref() == Some(&*row));
            let Some((_, Piece::Setting { range, .. })) = piece else {
                assert!(k == instruments::Kind::Drums, "{k:?} {row}");
                continue;
            };
            let normal = range.ends_with(&format!("Normally {}", p.show(p.default)));
            let choice = matches!(
                p.unit,
                instruments::Unit::Choice(_) | instruments::Unit::Blend(_)
            );
            let ends = range.starts_with(&format!("{} to {}. ", p.show(p.min), p.show(p.max)));
            assert!(normal && (ends || choice), "{k:?} {row}: {range}");
            rows += 1;
        }
        assert!(rows > 0);
        count += rows;
    }
    println!("{count} ranges are those of the tables");
    assert!(count > 1500, "{count}");

    // Nobody has typed a range into a text, where it would go out of date.
    let mut bad = vec![];
    for t in blocks() {
        for r in &t.rows {
            let words: Vec<&str> = r.text.split_whitespace().collect();
            let number = |w: &str| w.starts_with(|c: char| c.is_ascii_digit());
            let unit = |w: &str| {
                let w = w.trim_end_matches(['.', ',', ';']);
                ["Hz", "kHz", "ms", "dB"].contains(&w) || w.ends_with('%')
            };
            for w in words.windows(4) {
                let one =
                    number(w[0]) && w[1] == "to" && number(w[2]) && (unit(w[3]) || unit(w[2]));
                if one || number(w[0]) && unit(w[1]) && w[2] == "to" && number(w[3]) {
                    bad.push(format!("{} {:?}: {}", t.id, r.names, r.text));
                }
            }
        }
    }
    none("ranges typed by hand", bad);
}

/// Whatever can have a curve is told somewhere, at the row that is meant.
#[test]
fn everything_that_can_be_automated_leads_to_its_text() -> anyhow::Result<()> {
    let mut s = crate::studio::demo()?;
    for (i, t) in s.tracks.iter_mut().enumerate() {
        t.lane.modular = modular::Patch::preset(i);
        for kind in sound::Kind::ALL.into_iter().skip(i * 12).take(12) {
            t.lane.sound.insert(None, sound::Module::new(kind))?;
        }
    }
    let (mut bad, mut count) = (BTreeSet::new(), 0);
    for i in 0..s.tracks.len() {
        for p in list(&s, Owner::Track(i)) {
            count += 1;
            let Some(place) = focus::of_param(&p) else {
                bad.insert(format!("{p:?} has no topic"));
                continue;
            };
            let a = Texts::default().article(&place);
            let told = a.pieces.iter().any(|x| x.0 == place.row);
            if english().topic(&place.topic).is_none() || !told {
                bad.insert(format!(
                    "{p:?} is not told in {} {:?}",
                    place.topic, place.row
                ));
            }
        }
    }
    assert!(count > 300, "{count}");
    none("settings", bad.into_iter().collect());
    Ok(())
}

/// Pages, controls and keys have the names that the program shows, so a text
/// that quotes one has to be right.
#[test]
fn quoted_names_are_on_the_screen() {
    let mut known: BTreeSet<String> = BTreeSet::new();
    for c in controls::all() {
        known.extend([c.group, c.label].map(str::to_lowercase));
        known.extend(c.label.split(" / ").map(str::to_lowercase));
    }
    for c in &registry().list {
        known.insert(c.name.to_lowercase());
        known.insert(c.category.to_lowercase());
    }
    for t in Thing::all() {
        known.insert(t.name().to_lowercase());
        for f in t.facts() {
            known.insert(f.name.to_lowercase());
            known.extend(f.group.map(|g| g.to_lowercase()));
            let r = f.range;
            known.extend(
                r.into_iter()
                    .flat_map(|r| r.names)
                    .map(|n| n.to_lowercase()),
            );
        }
    }
    let sources = crate::studio::help::text_tests::drawn();
    let mut bad = vec![];
    for t in blocks() {
        for text in texts(t) {
            // That topic is a list of what has gone, each with what is there now.
            let gone = t.id == "guide.older-pages";
            let text = text.split_once(": ").filter(|_| gone).map_or(text, |x| x.1);
            for q in text.split('“').skip(1).filter_map(|q| q.split_once('”')) {
                let name = q.0.trim_end_matches([',', '.']);
                let quoted = format!("\"{name}");
                let shown = known.contains(&name.to_lowercase()) || sources.contains(&quoted);
                if !shown && !name.contains('{') {
                    bad.push(format!("{}: “{name}”", t.id));
                }
            }
        }
    }
    none("quoted names that are nowhere", bad);
}
/// The code that draws names which are in no table.
fn drawn() -> String {
    [
        include_str!("../../workspace.rs"),
        include_str!("../panels.rs"),
        include_str!("../palette.rs"),
        include_str!("../keymap/sets.rs"),
        include_str!("../outgoing/page.rs"),
        include_str!("../midi.rs"),
        include_str!("../routing.rs"),
        include_str!("../patch.rs"),
        include_str!("../clip.rs"),
        include_str!("../settings.rs"),
        include_str!("../modulation.rs"),
        include_str!("../inspector.rs"),
        include_str!("../launch.rs"),
        include_str!("../launch/sweeps.rs"),
        include_str!("../launch/ways.rs"),
        include_str!("../../../../desktop/src/session/launcher.rs"),
        include_str!("../../../../desktop/src/session/launcher/manner.rs"),
        include_str!("../bounce/master.rs"),
        include_str!("../../../../desktop/src/session/launcher/sweeps.rs"),
        include_str!("../../workspace/again.rs"),
        include_str!("../help.rs"),
        include_str!("../wires.rs"),
        include_str!("../browser/keep.rs"),
        include_str!("../../workspace/browser.rs"),
        include_str!("../../workspace/inside.rs"),
        include_str!("../browser/inside.rs"),
        include_str!("../../workspace/start.rs"),
        include_str!("../../workspace/templates.rs"),
        include_str!("../templates.rs"),
        include_str!("../../../../desktop/src/audio/mastering/ranges.rs"),
        include_str!("../../workspace/curves.rs"),
        include_str!("../../workspace/tables.rs"),
        include_str!("../waves.rs"),
        include_str!("../../workspace/modulation_more.rs"),
        include_str!("../variants.rs"),
        include_str!("../nest/panel.rs"),
        include_str!("../../workspace/stretch.rs"),
        include_str!("../touch/held.rs"),
        include_str!("../windows.rs"),
        include_str!("../displays.rs"),
        include_str!("../../../../desktop/src/session/library/query.rs"),
        include_str!("../roll/desk.rs"),
        include_str!("../strips.rs"),
        include_str!("../../workspace/strips/tall.rs"),
        include_str!("../../../../desktop/src/session/notefx.rs"),
    ]
    .concat()
}

#[test]
fn the_reader_of_the_files_tells_what_it_cannot_use() {
    let (topics, bad) = parse(
        "nothing yet\narea: One\norder: 3\n# a.One\ntitle: First\nsee: a.Two, a.Three\n\
         A line with [a.Two|words] and <file.save>, < 3 and [plain].\n- An item\n## A heading\n\
         = Mix, Level #: Both.\n= [Group] Type: One of a group.\n> Low: Out.\n! x.y x.*: Told.\n\
         # a.One\nAgain.\n",
    );
    assert_eq!(bad.len(), 2, "{bad:?}");
    let t = &topics[0];
    assert_eq!((t.area.as_str(), t.order), ("One", 3));
    assert_eq!(t.see, ["a.Two", "a.Three"]);
    assert_eq!(t.row(Mark::Setting, None, "Level 12"), Some(0));
    assert_eq!(t.row(Mark::Setting, None, "Level"), None);
    assert_eq!(t.row(Mark::Setting, Some("Group"), "Type"), Some(1));
    assert_eq!(t.row(Mark::Setting, Some("Other"), "Type"), None);
    assert_eq!(t.row(Mark::Output, None, "Low"), Some(2));
    let Line::Text(line) = &t.lines[0] else {
        panic!()
    };
    let want = [
        Span::Text("A line with ".into()),
        Span::Link("a.Two".into(), "words".into()),
        Span::Text(" and ".into()),
        Span::Key("file.save".into()),
        Span::Text(", < 3 and [plain].".into()),
    ];
    assert_eq!(spans(line), want);
}

/// How much there is, for the notes of a release.
#[test]
fn what_the_help_has() {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    let mut words = 0;
    for t in blocks() {
        *kinds
            .entry(t.id.split('.').next().unwrap_or_default())
            .or_default() += 1;
        words += texts(t)
            .iter()
            .map(|x| x.split_whitespace().count())
            .sum::<usize>();
    }
    let facts: usize = Thing::all().iter().map(|t| t.facts().len()).sum();
    let controls = controls::all().count();
    let commands = registry()
        .list
        .iter()
        .filter(|c| !matches!(c.run, Run::Control(..)))
        .count();
    let aliased = controls::all().filter(|c| action_of(c).is_some()).count();
    println!("topics by kind: {kinds:?}");
    println!("{words} words, {facts} settings and ports, {commands} commands");
    println!("{controls} controls, {aliased} of them with an action");
    assert!(words > 30_000);
}

/// A line with a picture names one that there is, and none is left out.
#[test]
fn every_small_picture_is_shown_once() {
    let mut told: Vec<String> = vec![];
    for t in blocks() {
        for l in &t.lines {
            if let Line::Picture(name, text) = l {
                assert!(
                    text.chars().count() >= 15,
                    "{} says little of {name}",
                    t.id
                );
                told.push(name.clone());
            }
        }
    }
    let all = pictures::all();
    assert_eq!(told, all);
    let shown: Vec<_> = all.iter().filter_map(|n| pictures::find(n)).collect();
    assert_eq!(shown.len(), all.len());
    for (i, (name, values)) in shown.iter().enumerate() {
        assert!(values.iter().all(|v| (-1. ..=1.).contains(v)), "{name}");
        assert!(shown[..i].iter().all(|s| s.1 != *values), "{name}");
        let made = pictures::drawing(values);
        assert_eq!(made.matches("<rect").count(), values.len());
    }
}
