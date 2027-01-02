// SPDX-License-Identifier: GPL-3.0-or-later
//! The open format for sampled instruments: a ZIP archive, by its name a
//! `.multisample`, with a list of samples in XML and the audio files beside it.
//!
//! It holds samples over keys and velocities with their tuning, level and
//! loop, which of them take turns, a knob that chooses among them, and some
//! words about the sound. It knows no filters, envelopes or modulation, so
//! what is written says what stays behind (`misses`).
//!
//! Places are frames of the audio file. What is written has the samples as the
//! project has them, in 32 bits at the rate of files, so that they come back
//! to the bit.
use super::{
    super::{xml, zip::*, Fate},
    *,
};
use crate::audio::instruments::{Origin, Way, GROUP_COUNT, TURNS};
use std::{
    collections::BTreeMap,
    io::{BufWriter, Seek},
};

pub const OPEN: &str = "multisample";
const MAP: &str = "multisample.xml";
/// Largest list of samples. Ours with the most zones takes half a megabyte.
const MOST: u64 = 16 << 20;
/// Places of the knob "Select" of the format.
const PLACES: f32 = 128.;

// ------------------------------------------------------------------ reading

/// What one sample of the list says, before its groups are known.
struct Row {
    zone: Zone,
    /// Which of the groups of the file it is in.
    group: Option<usize>,
    /// Places of the knob that play it: from, to and how they fade.
    select: Option<(u8, u8, u8)>,
    turns: bool,
}
pub(super) fn read(path: &Path, progress: &Progress) -> Result<Sound> {
    let mut zip = Archive::open(BufReader::new(File::open(path)?))?;
    let text = zip
        .read(MAP, MOST)
        .context("This is not a file with several samples")?;
    let doc = xml::Document::parse(text).context("The list of samples is damaged")?;
    let root = doc.root();
    ensure!(
        root.name() == "multisample",
        "This is not a file with several samples"
    );
    let mut report = Report::default();
    let mut groups = vec![];
    let mut all = vec![];
    for e in root.children() {
        match e.name() {
            "group" => groups.push(e.attr("name").unwrap_or_default().into_owned()),
            "sample" => all.push(e),
            // Older files have their samples in layers.
            "layer" => all.extend(e.children().filter(|e| e.name() == "sample")),
            "generator" | "category" | "creator" | "description" | "keywords" => {}
            other => report.lost(format!("Element {}", tidy(other, 40))),
        }
    }
    ensure!(!all.is_empty(), "This file has no samples");
    if all.len() > MAX_ZONES {
        report.lost(format!("Samples after the first {MAX_ZONES}"));
        all.truncate(MAX_ZONES);
    }
    // One file is unpacked at a time, and only once.
    let room = tempfile::tempdir()?;
    let mut shelf = Shelf::new(progress);
    let mut known: HashMap<String, Option<(u16, f64, Hint)>> = HashMap::new();
    let mut rows: Vec<Row> = vec![];
    for e in all {
        let name = e.attr("file").unwrap_or_default().replace('\\', "/");
        let short = tidy(&name, 80);
        let found = match known.get(&name) {
            Some(found) => *found,
            None => {
                let found = match zip.has(&name) {
                    true => {
                        let path = room.path().join(known.len().to_string());
                        let found = unpack(&mut zip, &name, &path, &mut shelf);
                        let _ = std::fs::remove_file(&path);
                        found.with_context(|| format!("Sample {short}"))?
                    }
                    false => None,
                };
                if found.is_none() {
                    report.of(Fate::Dropped, "Not found or not readable", short);
                }
                known.insert(name.clone(), found);
                found
            }
        };
        let Some((sample, scale, _)) = found else {
            continue;
        };
        let frames = shelf.bank[sample as usize].frames;
        let stem = Path::new(&name).file_stem().unwrap_or_default();
        let zone = Zone::new(tidy(&stem.to_string_lossy(), 80), sample, frames, 60);
        match row(zone, e, scale, groups.len(), &mut report) {
            Some(row) => rows.push(row),
            None => report.of(Fate::Dropped, "Samples that no key can play", short_of(e)),
        }
    }
    ensure!(!rows.is_empty(), "None of its samples could be read");
    take_turns(&mut rows, &mut report);
    let mut patch = plain();
    let fade = share(&mut rows, &mut report);
    if let Some((fade, ranges)) = fade {
        patch.set("groups.fade", fade);
        for (number, low, high) in ranges {
            patch.set(&format!("group{number}.low"), low);
            patch.set(&format!("group{number}.high"), high);
        }
    }
    patch.zones = rows.into_iter().map(|r| r.zone).collect();
    patch.name = tidy(&root.attr("name").unwrap_or_default(), 40);
    let said = |name: &str| root.child(name).map(|e| e.text().into_owned());
    let tags = root.child("keywords").map(|k| {
        let words = k.children().filter(|e| e.name() == "keyword");
        words.map(|e| e.text().into_owned()).collect()
    });
    patch.origin = Origin {
        category: said("category").unwrap_or_default(),
        maker: said("creator").unwrap_or_default(),
        comment: said("description").unwrap_or_default(),
        tags: tags.unwrap_or_default(),
    }
    .tidy();
    report.kept(format!("{} zones", patch.zones.len()));
    if let Some(o) = &patch.origin {
        let words = [o.category.as_str(), o.maker.as_str()];
        let words = words.into_iter().chain(o.tags.iter().map(String::as_str));
        let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
        if !words.is_empty() {
            report.kept(format!("Said about it: {}", words.join(", ")));
        }
    }
    for name in groups {
        if !name.trim().is_empty() && !ours(&name) {
            report.of(Fate::Dropped, "Names of groups", tidy(&name, 40));
        }
    }
    Ok(Sound {
        patch,
        bank: shelf.bank,
        report,
    })
}
fn short_of(e: xml::Element<'_>) -> String {
    tidy(&e.attr("file").unwrap_or_default(), 80)
}
/// The name of a group that was written here.
fn ours(name: &str) -> bool {
    let number = name.strip_prefix("Group ").and_then(|n| n.parse().ok());
    number.is_some_and(|n: usize| (1..=GROUP_COUNT).contains(&n))
}
/// Take one sample out of the archive. None if it is no sound that is read
/// here, and an error if the archive is damaged.
fn unpack<R: Read + Seek>(
    zip: &mut Archive<R>,
    name: &str,
    path: &Path,
    shelf: &mut Shelf<'_>,
) -> Result<Option<(u16, f64, Hint)>> {
    let mut file = File::create_new(path)?;
    let progress = shelf.progress;
    zip.copy(name, &mut file, |_| progress.step(0))?;
    file.flush()?;
    drop(file);
    // No other program is asked about what came out of an archive.
    match decode::open(path) {
        Ok(Some(_)) => shelf.take(path),
        _ => Ok(None),
    }
}
/// A whole number of some range, or what stands there if nothing is said.
fn whole(e: Option<xml::Element<'_>>, name: &str, usual: u8) -> u8 {
    let x = e.and_then(|e| e.number(name));
    x.map_or(usual, |x| x.round().clamp(0., 127.) as u8)
}
/// Low, high and the fades of both.
fn range(e: Option<xml::Element<'_>>, low: u8) -> [u8; 4] {
    [
        whole(e, "low", low),
        whole(e, "high", 127),
        whole(e, "low-fade", 0),
        whole(e, "high-fade", 0),
    ]
}
/// A sample of the list as a zone. None if it could never play.
fn row(
    mut z: Zone,
    e: xml::Element<'_>,
    scale: f64,
    groups: usize,
    report: &mut Report,
) -> Option<Row> {
    let frames = z.end;
    let place = |v: f64| (v.max(0.) * scale).round().min(frames as f64) as u64;
    z.start = e.number("sample-start").map_or(0, place);
    z.end = e.number("sample-stop").map_or(frames, place);
    let gain = e.number("gain").unwrap_or(0.) as f32;
    z.gain = gain.clamp(-60., 24.);
    if z.gain != gain {
        report.of(
            Fate::Approximated,
            "Levels outside of −60 to 24 dB",
            short_of(e),
        );
    }
    z.turned = e.flag("reverse").unwrap_or(false);
    for (i, name) in ["parameter-1", "parameter-2", "parameter-3"]
        .iter()
        .enumerate()
    {
        let x = e.number(name).unwrap_or(0.);
        if x != 0. {
            z.set_worth(0, i, x as f32);
        }
    }
    let key = e.child("key");
    [z.low, z.high, z.fades[0], z.fades[1]] = range(key, 0);
    [z.soft, z.loud, z.fades[2], z.fades[3]] = range(e.child("velocity"), 1);
    z.soft = z.soft.max(1);
    if z.low > z.high || z.soft > z.loud || z.start >= z.end {
        return None;
    }
    let root = key.and_then(|k| k.number("root")).unwrap_or(60.);
    let mut root = root.clamp(0., 127.);
    let mut tune = key.and_then(|k| k.number("tune")).unwrap_or(0.);
    let track = key.map_or(1., |k| match k.flag("track") {
        Some(on) => f64::from(u8::from(on)),
        None => k.number("track").unwrap_or(1.),
    });
    if track != 1. {
        if z.low == z.high {
            // For a single key that only says at which pitch it plays.
            let key = f64::from(z.low);
            tune += (key - root) * track;
            root = key;
        } else {
            report.of(
                Fate::Dropped,
                "How far the pitch follows the keys",
                short_of(e),
            );
        }
    }
    set_pitch(&mut z, root, tune);
    if let Some(l) = e.child("loop") {
        let mode = l.attr("mode").unwrap_or_default();
        let there = ["loop", "ping-pong"].contains(&&*mode);
        if there {
            let from = l.number("start").map_or(z.start, place);
            let to = l.number("stop").map_or(z.end, place);
            z.bounce = mode == "ping-pong";
            let fade = l.number("fade").unwrap_or(0.).clamp(0., 1.);
            let want = (fade * to.saturating_sub(from) as f64).round() as u64;
            fit(&mut z, Some((from, to)), want);
            if z.repeat.is_none() {
                report.of(Fate::Dropped, "Loops without any length", short_of(e));
            } else if z.fade != want {
                let what = "Crossfades of loops that begin too soon for them";
                report.of(Fate::Approximated, what, short_of(e));
            }
            z.bounce &= z.repeat.is_some();
        } else if !["off", ""].contains(&&*mode) {
            report.of(Fate::Dropped, "Kinds of loop", tidy(&mode, 40));
        }
    }
    let select = e.child("select").map(|s| {
        let [low, high, a, b] = range(Some(s), 0);
        (low, high, a.max(b))
    });
    let select = select.filter(|s| (s.0, s.1) != (0, 127));
    if select.is_some_and(|s| s.0 > s.1) {
        return None;
    }
    let group = e.number("group").filter(|g| *g >= 0.);
    Some(Row {
        zone: z,
        group: group.map(|g| g as usize).filter(|g| *g < groups),
        select,
        turns: e.attr("zone-logic").is_some_and(|l| l == "round-robin"),
    })
}
/// The root key and a tuning in semitones. What a zone cannot tune, its root
/// does.
fn set_pitch(z: &mut Zone, root: f64, tune: f64) {
    // A root between two keys is a tuning as well.
    let near = root.round();
    let mut cents = ((tune.clamp(-256., 256.) - (root - near)) * 100.).round();
    let mut root = near;
    if cents.abs() > 1_200. {
        let more = (cents / 100.).round();
        root -= more;
        cents -= more * 100.;
    }
    let held = root.clamp(0., 127.);
    cents += (held - root) * 100.;
    z.root = held as u8;
    z.cents = cents.clamp(-1_200., 1_200.) as i16;
}
/// Those on the same keys and velocities play one after the other, in the
/// order of the list.
fn take_turns(rows: &mut [Row], report: &mut Report) {
    let mut counts: HashMap<_, u8> = HashMap::new();
    let place = |r: &Row| {
        let z = &r.zone;
        ((z.low, z.high, z.soft, z.loud), r.select)
    };
    for r in rows.iter_mut().filter(|r| r.turns) {
        let count = counts.entry(place(r)).or_default();
        if *count == TURNS {
            report.lost(format!("Turns after the first {TURNS}"));
            continue;
        }
        *count += 1;
        r.zone.turn = *count;
    }
    // Places that lie over each other in part count together here.
    let all: Vec<_> = counts.keys().map(|k| k.0).collect();
    let crossed = all.iter().enumerate().any(|(i, a)| {
        all[..i].iter().any(|b| {
            a != b && a.0 <= b.1 && b.0 <= a.1 && a.2 <= b.3 && b.2 <= a.3
        })
    });
    if crossed {
        report.rough("Turns of samples whose keys or velocities are not the same");
    }
}
/// Number of a group with the share of the knob from which and to which it is
/// heard.
type Ranges = Vec<(u8, f32, f32)>;
/// Give zones the shared groups that stand for the groups of the file and for
/// where its knob "Select" plays them. What comes back is the fade between
/// groups and their places, if the knob chooses any.
fn share(rows: &mut [Row], report: &mut Report) -> Option<(f32, Ranges)> {
    type Wish = (Option<usize>, Option<(u8, u8)>);
    let wish = |r: &Row| -> Wish { (r.group, r.select.map(|s| (s.0, s.1))) };
    let mut all: Vec<Wish> = vec![];
    for r in rows.iter() {
        if wish(r) != (None, None) && !all.contains(&wish(r)) {
            all.push(wish(r));
        }
    }
    let mut named = true;
    if all.len() > GROUP_COUNT {
        // What is heard comes before what only keeps order.
        report.lost(format!("Groups of the file, as there are {GROUP_COUNT} here"));
        named = false;
        all.iter_mut().for_each(|w| w.0 = None);
        all.sort();
        all.dedup();
        all.retain(|w| w.1.is_some());
        if all.len() > GROUP_COUNT {
            let text = format!("Places of the knob “Select” after the first {GROUP_COUNT}");
            report.lost(text);
            all.truncate(GROUP_COUNT);
        }
    }
    // A group keeps its number where that is free.
    let mut numbers = [None::<Wish>; GROUP_COUNT];
    let mut later = vec![];
    for w in all {
        match w.0.and_then(|g| numbers.get_mut(g)) {
            Some(free @ None) => *free = Some(w),
            _ => later.push(w),
        }
    }
    for w in later {
        if let Some(free) = numbers.iter_mut().find(|n| n.is_none()) {
            *free = Some(w);
        }
    }
    for r in rows.iter_mut() {
        let mut w = wish(r);
        if !named {
            w.0 = None;
        }
        let at = numbers.iter().position(|n| *n == Some(w));
        r.zone.group = at.map_or(0, |i| i as u8 + 1);
    }
    let fades: Vec<u8> = rows.iter().filter_map(|r| Some(r.select?.2)).collect();
    let fade = *fades.iter().max()?;
    if fades.iter().any(|f| *f != fade) {
        report.rough("Fades of the knob “Select”, which are the same for all groups here");
    }
    let part = |x: f32| x * 100. / PLACES;
    let ranges = numbers.iter().zip(1..).filter_map(|(w, number)| {
        let (low, high) = (*w)?.1?;
        Some((number, part(low.into()), part(f32::from(high) + 1.)))
    });
    Some((part(fade.into()), ranges.collect()))
}

// ------------------------------------------------------------------ writing

/// The zones that are written, in this order.
fn order(patch: &Patch) -> Vec<usize> {
    let zones = &patch.zones;
    let place = |z: &Zone| (z.low, z.high, z.soft, z.loud, z.group);
    let mut all: Vec<usize> = (0..zones.len()).filter(|&i| !zones[i].late).collect();
    // Turns go by the order of the list.
    let mut first: BTreeMap<_, usize> = BTreeMap::new();
    for &i in all.iter().filter(|&&i| in_turn(&zones[i])) {
        first.entry(place(&zones[i])).or_insert(i);
    }
    all.sort_by(|&a, &b| {
        let key = |i: usize| {
            let z = &zones[i];
            match in_turn(z) {
                true => (first[&place(z)], z.turn, z.chance.map_or(0., |c| c.0)),
                false => (i, 0, 0.),
            }
        };
        let (a, b) = (key(a), key(b));
        (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2))
    });
    all
}
/// It plays in turn with others, or by chance, which the format does not tell
/// apart.
fn in_turn(z: &Zone) -> bool {
    z.turn > 0 || z.chance.is_some()
}
fn of(patch: &Patch, id: &str) -> f32 {
    patch.get(id).unwrap_or(0.)
}
fn of_group(patch: &Patch, group: u8, id: &str) -> f32 {
    match group {
        0 => 0.,
        n => of(patch, &format!("group{n}.{id}")),
    }
}
/// Level and tuning that a zone is heard at, in decibels and semitones.
fn heard(patch: &Patch, z: &Zone) -> (f32, f64) {
    let gain = z.gain + of_group(patch, z.group, "level") + of(patch, "play.level");
    let whole = of_group(patch, z.group, "tune") + of(patch, "play.tune");
    let cents = f32::from(z.cents) + of(patch, "play.fine");
    (gain, f64::from(whole) + f64::from(cents) / 100.)
}
/// Settings that the numbers of the samples carry.
const CARRIED: [&str; 5] = [
    "play.level",
    "play.tune",
    "play.fine",
    "groups.fade",
    "groups.select",
];

/// What a sampler has that the format cannot hold.
pub fn misses(patch: &Patch) -> Report {
    let mut r = Report::default();
    let usual = plain();
    let layout = patch.kind.layout();
    let used: Vec<u8> = patch.zones.iter().map(|z| z.group).collect();
    for i in 0..patch.values().len() {
        let (id, prefix) = (layout.id(i), layout.prefix(i));
        if patch.at(i) == usual.at(i) || CARRIED.contains(&id.as_str()) {
            continue;
        }
        let number = prefix.strip_prefix("group").and_then(|p| {
            let digits = p.trim_end_matches("_env");
            digits.parse::<u8>().ok()
        });
        if let Some(n) = number {
            // Level, tuning and places go into the samples.
            let carried = ["level", "tune", "low", "high"];
            let name = id.rsplit('.').next().unwrap_or_default();
            if !used.contains(&n) || carried.contains(&name) && !prefix.ends_with("_env") {
                continue;
            }
        }
        r.of(Fate::Dropped, layout.title(i), layout.param(i).name);
    }
    let chosen = used.iter().any(|g| selected(patch, *g).is_some());
    if chosen && of(patch, "groups.select") != 0. {
        r.lost("Where the knob “Select” stands");
    }
    for (z, number) in patch.zones.iter().zip(1..) {
        let name = match z.name.is_empty() {
            true => format!("zone {number}"),
            false => z.name.clone(),
        };
        let parts: [(bool, &str); 11] = [
            (z.late, "Zones that play when the key comes up, left out"),
            (z.pan != 0., "Pan of zones"),
            (z.once, "Zones that play to their end"),
            (z.way != Way::Repitch, "Other ways to play than by speed"),
            (z.leave, "Loops that end with the key"),
            (
                z.choke != 0 || z.choked_by != 0,
                "Zones that cut each other off",
            ),
            (!z.marks.is_empty(), "Slices"),
            (z.own.is_some(), "Envelopes and cutoffs of zones"),
            (
                z.values.iter().any(|v| v.0 != 0),
                "Values of slices after the first",
            ),
            (z.stretch.is_some() || z.beats != 0., "How zones are stretched"),
            (
                z.bounce && z.fade > 0,
                "Crossfades of loops that go back and forth",
            ),
        ];
        for (_, what) in parts.iter().filter(|p| p.0) {
            r.of(Fate::Dropped, *what, name.clone());
        }
        if z.chance.is_some() {
            let what = "Zones that play by chance, which take turns instead";
            r.of(Fate::Approximated, what, name.clone());
        }
    }
    let places = patch.zones.iter().filter(|z| in_turn(z) && !z.late);
    let mut places: Vec<_> = places
        .map(|z| {
            let place = (z.low, z.high, z.soft, z.loud, z.group);
            (place, z.turn, z.chance.map_or(0, |c| c.0.to_bits()))
        })
        .collect();
    let count = places.len();
    places.sort_unstable();
    places.dedup();
    if places.len() < count {
        r.rough("Zones that share a turn, which play one after the other instead");
    }
    r.sort();
    r
}
/// From where to where the knob "Select" plays a group, if it chooses.
fn selected(patch: &Patch, group: u8) -> Option<(u8, u8)> {
    if group == 0 {
        return None;
    }
    let place = |id: &str| (of_group(patch, group, id) * PLACES / 100.).round();
    let (low, high) = (place("low"), place("high"));
    let low = low.clamp(0., 127.);
    let out = (low as u8, (high - 1.).clamp(low, 127.) as u8);
    Some(out).filter(|o| *o != (0, 127))
}
/// Letters that every system can have in a file name.
fn file_names(patch: &Patch, count: usize) -> Vec<String> {
    (0..count)
        .map(|i| {
            let mine = patch.zones.iter().find(|z| z.sample as usize == i);
            let name = bundle::plain_name(mine.map_or("", |z| &z.name));
            format!("{:04} {name}.wav", i + 1).replace(" .wav", ".wav")
        })
        .collect()
}

/// Write a sampler with its samples for other programs, and say what stays
/// behind. Refuses to replace a file. `about` holds the
/// words about the sound.
pub fn write_open(
    path: &Path,
    patch: &Patch,
    bank: &Bank,
    about: &Origin,
    progress: &Progress,
) -> Result<Report> {
    ensure!(patch.kind == Kind::Sampler, "Only samplers can be written");
    ensure!(!patch.zones.is_empty(), "Add a sample first");
    let mut report = misses(patch);
    let mut sound = patch.clone();
    let order = order(&sound);
    ensure!(
        !order.is_empty(),
        "All zones play when a key comes up, which this format cannot hold"
    );
    sound.zones = order.iter().map(|&i| patch.zones[i].clone()).collect();
    let used = sound.compact();
    let all: Vec<&Arc<Media>> = used
        .iter()
        .map(|i| bank.get(*i as usize).context("Missing sample"))
        .collect::<Result<_>>()?;
    if all.iter().any(|m| m.has_original()) {
        report.rough("Samples that were recorded at another rate are written at 48 kHz");
    }
    let files = file_names(&sound, all.len());
    let text = list(&sound, &files, about, &mut report);
    ensure!(text.len() as u64 <= MOST, "The list of samples is too long");
    report.kept(format!("{} zones", sound.zones.len()));
    report.sort();
    progress.begin(all.iter().map(|m| m.frames * 8).sum());
    atomic_file(path, false, |out| {
        let mut zip = Builder::new(BufWriter::with_capacity(1 << 18, out));
        zip.text(MAP, text.as_bytes())?;
        for (name, m) in files.iter().zip(&all) {
            let head = media::header(m.frames)?;
            zip.stored(name, head.len() as u64 + m.frames * 8, |put| {
                put(&head)?;
                super::super::frames(m, 0, m.frames, progress, put)
            })?;
        }
        zip.finish()?;
        Ok(())
    })?;
    Ok(report)
}
fn list(sound: &Patch, files: &[String], about: &Origin, report: &mut Report) -> String {
    let mut w = xml::Writer::new();
    w.start("multisample").attr("name", &sound.name);
    w.text("generator", "TrackCraft");
    w.text("category", &about.category);
    w.text("creator", &about.maker);
    w.text("description", &about.comment);
    w.start("keywords");
    for t in &about.tags {
        w.text("keyword", t);
    }
    w.end();
    // All up to the last one, so that each keeps its number.
    let groups = sound.zones.iter().map(|z| z.group).max().unwrap_or(0);
    for n in 1..=groups {
        w.start("group").attr("name", format!("Group {n}")).end();
    }
    let fade = (of(sound, "groups.fade") * PLACES / 100.).round();
    for z in &sound.zones {
        let (gain, tune) = heard(sound, z);
        if !(-60. ..=24.).contains(&gain) {
            report.of(
                Fate::Approximated,
                "Levels outside of −60 to 24 dB",
                z.name.clone(),
            );
        }
        let gain = gain.clamp(-60., 24.);
        w.start("sample").attr("file", &files[z.sample as usize]);
        w.attr("sample-start", z.start).attr("sample-stop", z.end);
        // The shortest digits that give the same number back.
        w.attr("gain", format_args!("{gain:?}"));
        if z.group > 0 {
            w.attr("group", z.group - 1);
        }
        for (name, x) in ["parameter-1", "parameter-2", "parameter-3"]
            .iter()
            .zip(z.worth(0))
        {
            w.attr(name, format_args!("{x:?}"));
        }
        w.attr("reverse", z.turned);
        let logic = match in_turn(z) {
            true => "round-robin",
            false => "always-play",
        };
        w.attr("zone-logic", logic);
        w.start("key").attr("root", z.root).number("track", 1.);
        w.number("tune", (tune * 1e6).round() / 1e6);
        edges(&mut w, (z.low, z.high), (z.fades[0], z.fades[1]));
        w.start("velocity");
        edges(&mut w, (z.soft, z.loud), (z.fades[2], z.fades[3]));
        if let Some(range) = selected(sound, z.group) {
            let fade = fade.clamp(0., 127.) as u8;
            w.start("select");
            edges(&mut w, range, (fade, fade));
        }
        w.start("loop");
        match z.repeat {
            Some((a, b)) => {
                let mode = if z.bounce { "ping-pong" } else { "loop" };
                let fade = if z.bounce { 0 } else { z.fade };
                w.attr("mode", mode).attr("start", a).attr("stop", b);
                w.number("fade", fade as f64 / (b - a) as f64);
            }
            None => {
                w.attr("mode", "off").attr("start", z.start);
                w.attr("stop", z.end).number("fade", 0.);
            }
        }
        w.end().end();
    }
    w.finish()
}
/// The rest of an element with a range, and its end.
fn edges(w: &mut xml::Writer, (low, high): (u8, u8), (a, b): (u8, u8)) {
    w.attr("low", low).attr("high", high);
    w.attr("low-fade", a).attr("high-fade", b).end();
}
