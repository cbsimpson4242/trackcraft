// SPDX-License-Identifier: GPL-3.0-or-later
//! The window for wavetables as a person uses it, for everything that reads
//! one: by keys, by pointer, with the library and with files that are dropped.
use super::{super::shell_tests::*, *};
use crate::audio::{
    instruments::Patch,
    modular::{self, Kind as Node},
    modulation::Kind as Mover,
};
use browser::tests::{begin, search, settle};
use std::{
    f32::consts::TAU,
    time::{Duration, Instant},
};

/// What reads a table.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    First,
    Second,
    Parts,
    Module(Node),
    Mover,
}
const PLACES: [Place; 6] = [
    Place::First,
    Place::Second,
    Place::Parts,
    Place::Module(Node::Wavetable),
    Place::Module(Node::TableLfo),
    Place::Mover,
];

fn open(dir: &Path) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    begin(&mut a, dir);
    Ok(a)
}
/// A track of its own with one long note, played by this.
fn instrument(a: &mut Studio, kind: Sound) -> Result<()> {
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = vec![session::Note {
        tick: 0,
        key: 57,
        len: 1500,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }];
    seq.play_with(Patch::new(kind));
    let t = session::sequence_track("Keys".into(), seq, session::Voice::Saw, 0, &[])?;
    a.now.session.tracks.push(t);
    a.now.track = a.now.session.tracks.len() - 1;
    a.tidy();
    a.open_instrument()?;
    see(a);
    Ok(())
}
/// Go to this place, so that it has the focus.
fn at_place(a: &mut Studio, place: Place) -> Result<()> {
    match place {
        Place::First | Place::Second => {
            instrument(a, Sound::Wavetable)?;
            a.midi.inst.waves.osc = usize::from(place == Place::Second);
        }
        Place::Parts => instrument(a, Sound::Parts)?,
        Place::Module(kind) => {
            let mut p = modular::Patch::default();
            let at = p.add(modular::Node::new(kind))?;
            let id = p.nodes[at].id;
            a.now.session.tracks[a.now.track].lane.modular = p;
            a.action(Tab(Tab::Tools(11)))?;
            see(a);
            a.patch.focus = Some(id);
        }
        Place::Mover => {
            a.action(Tab(Tab::Tools(super::modulation::PAGE)))?;
            a.sway_new(Mover::Scan)?;
            a.action(Tab(Tab::Tools(super::modulation::PAGE)))?;
        }
    }
    see(a);
    Ok(())
}
fn places_of(dir: &Path) -> Result<Vec<(Place, Studio)>> {
    let mut out = vec![];
    for place in PLACES {
        let mut a = open(dir)?;
        at_place(&mut a, place).with_context(|| format!("{place:?}"))?;
        a.perform(commands::index("table.edit"))
            .with_context(|| format!("{place:?}"))?;
        assert!(a.milling(), "{place:?}");
        assert_eq!(a.layers()[0], commands::Context::Bench, "{place:?}");
        out.push((place, a));
    }
    Ok(out)
}
fn patch(a: &Studio) -> Option<&Patch> {
    let lane = &a.now.session.tracks[a.now.track].lane;
    lane.sequence.as_ref()?.patch.as_deref()
}
fn own(a: &Studio) -> Option<Own> {
    a.tables_own().cloned()
}
fn bench(a: &Studio) -> &Bench {
    a.desk.bench.as_ref().expect("the window")
}
fn face(a: &mut Studio, face: Face) -> Result<()> {
    while bench(a).face != face {
        key(a, "Tab")?;
    }
    Ok(())
}
/// The project can be saved and opened, and has the same table.
fn sound(a: &Studio, dir: &Path) -> Result<()> {
    let path = dir.join("Kept.tcs");
    a.now.session.save(&path, true)?;
    let again = Session::open(&path)?;
    ensure!(
        own_in(&again, bench(a).goal).flatten().cloned() == own(a),
        "It is read otherwise"
    );
    Ok(())
}
/// Cycles that are not alike: saws and sines of different strength with a bit
/// that does not swing.
fn rough() -> Own {
    let wave = |k: usize| -> Vec<f32> {
        let x = |i: usize| i as f32 / 2048.;
        let of = |x: f32| (TAU * x + k as f32).sin() + 0.5 * (TAU * 3. * x).cos() * k as f32;
        (0..2048)
            .map(|i| 0.1 + 0.2 * of(x(i)) / (k + 1) as f32)
            .collect()
    };
    Own::of("Rough", 2048, &(0..5).map(wave).collect::<Vec<_>>()).unwrap()
}
fn give_rough(a: &mut Studio) -> Result<()> {
    let goal = bench(a).goal;
    a.tables_put(goal, "Test", rough())?;
    a.tables_follow();
    Ok(())
}
fn levels(own: &Own, i: usize) -> Vec<f64> {
    let all = own.parts(i);
    (1..=BARS).map(|h| sheet::polar(&all, h).0).collect()
}
/// A file with so many cycles, one behind the other.
fn file(dir: &Path, name: &str, count: usize, size: usize) -> Result<PathBuf> {
    let path = dir.join(name);
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut out = hound::WavWriter::create(&path, spec)?;
    for i in 0..count * size {
        let (x, k) = ((i % size) as f32 / size as f32, i / size + 1);
        out.write_sample(
            (1..=k)
                .map(|h| (TAU * h as f32 * x).sin() / h as f32)
                .sum::<f32>()
                * 0.4,
        )?;
    }
    out.finalize()?;
    Ok(path)
}

#[test]
fn every_action_of_the_window_is_one_step_and_an_undo_takes_it_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // By key, with the part of the window that has them.
    const ACTIONS: [(Face, &str); 24] = [
        (Face::Wave, "Up"),
        (Face::Wave, "Shift+Down"),
        (Face::Wave, "Delete"),
        (Face::Level, "Up"),
        (Face::Level, "Down"),
        (Face::Level, "Delete"),
        (Face::Phase, "Up"),
        (Face::Phase, "Shift+Down"),
        (Face::Phase, "Backspace"),
        (Face::Wave, "A"),
        (Face::Wave, "X"),
        (Face::Wave, "F"),
        (Face::Wave, "G"),
        (Face::Level, "F"),
        (Face::Level, "G"),
        (Face::Wave, "N"),
        (Face::Wave, "O"),
        (Face::Wave, "P"),
        (Face::Wave, "H"),
        (Face::Wave, "W"),
        (Face::Phase, "N"),
        (Face::Wave, "R"),
        (Face::Wave, "Shift+R"),
        (Face::Tables, "Enter"),
    ];
    for (place, mut a) in places_of(dir.path())? {
        settle(&mut a)?;
        // One cycle that is drawn, where a built-in table played.
        assert_eq!(own(&a), None, "{place:?}");
        key(&mut a, "Up")?;
        let drawn = own(&a).context("No table")?;
        assert_eq!(
            (drawn.cycles(), drawn.size()),
            (1, sheet::SIZE),
            "{place:?}"
        );
        key(&mut a, "Ctrl+Z")?;
        assert_eq!(own(&a), None, "{place:?}");
        give_rough(&mut a)?;
        // A clip that holds one note for a while.
        let sung: Vec<f32> = (0..48_000)
            .flat_map(|i| [(TAU * 220. * i as f32 / 48_000.).sin() * 0.5; 2])
            .collect();
        let voice = dir.path().join("Voice.wav");
        std::fs::copy(&session::bank::keep(&sung)?.path, &voice)?;
        let before = a.now.track;
        a.add_track(session::import(&voice)?)?;
        a.now.track = before;
        let last = a
            .waves_clips()
            .iter()
            .position(|c| c.2.starts_with("Voice"));
        a.midi.inst.waves.clip = last.context("No such clip")?;
        for (part, k) in ACTIONS {
            let what = format!("{place:?}, {part:?}, {k}");
            // From the last cycle back to the second, with that one marked.
            if let Some(b) = &mut a.desk.bench {
                (b.at, b.mark, b.bar, b.spot) = (4, Some(1), 3, 20);
            }
            face(&mut a, part)?;
            let (from, was) = (steps(&a), own(&a));
            key(&mut a, k).with_context(|| what.clone())?;
            settle(&mut a)?;
            assert_eq!(steps(&a), from + 1, "{what}: {}", a.status);
            assert_ne!(own(&a), was, "{what}");
            sound(&a, dir.path()).with_context(|| what.clone())?;
            key(&mut a, "Ctrl+Z")?;
            assert_eq!(own(&a), was, "{what}");
            key(&mut a, "Ctrl+Shift+Z")?;
            assert_ne!(own(&a), was, "{what}");
            key(&mut a, "Ctrl+Z")?;
            assert!(a.milling(), "{what}");
        }
        key(&mut a, "Esc")?;
        assert!(!a.milling());
    }
    Ok(())
}
#[test]
fn the_actions_do_what_they_say() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    at_place(&mut a, Place::First)?;
    a.tables_open()?;
    give_rough(&mut a)?;
    let was = rough();
    let go = |a: &mut Studio, at: usize, mark: Option<usize>| {
        let b = a.desk.bench.as_mut().unwrap();
        (b.at, b.mark) = (at, mark);
    };
    // Cycles are added and taken out where one is.
    go(&mut a, 2, Some(4));
    key(&mut a, "A")?;
    let now = own(&a).unwrap();
    assert_eq!(
        (now.cycles(), bench(&a).at, bench(&a).mark),
        (6, 3, Some(5))
    );
    assert_eq!((now.cycle(2), now.cycle(3)), (was.cycle(2), was.cycle(2)));
    key(&mut a, "X")?;
    assert_eq!(own(&a).unwrap(), was);
    assert_eq!(bench(&a).mark, Some(4));
    // Filled, the ends stay and what lies between goes from one to the other.
    for k in ["F", "G"] {
        go(&mut a, 4, Some(0));
        key(&mut a, k)?;
        let now = own(&a).unwrap();
        assert_eq!(
            (now.cycle(0), now.cycle(4)),
            (was.cycle(0), was.cycle(4)),
            "{k}"
        );
        let (a0, a2, a4) = (levels(&now, 0)[2], levels(&now, 2)[2], levels(&now, 4)[2]);
        assert!(a0 < a2 && a2 < a4, "{k}: {a0} {a2} {a4}");
        key(&mut a, "Ctrl+Z")?;
    }
    // Without a mark there is nothing to fill, and it says so.
    go(&mut a, 2, None);
    assert!(key(&mut a, "F").is_err());
    key(&mut a, "N")?;
    let now = own(&a).unwrap();
    for i in 0..5 {
        let peak = now.cycle(i).iter().fold(0f32, |a, x| a.max(x.abs()));
        assert!((peak - 1.).abs() < 1e-3, "cycle {i} reaches {peak}");
    }
    key(&mut a, "O")?;
    let now = own(&a).unwrap();
    for i in 0..5 {
        let mean = now.cycle(i).iter().sum::<f32>() / 2048.;
        assert!(mean.abs() < 1e-4, "cycle {i} stands at {mean}");
    }
    key(&mut a, "P")?;
    let now = own(&a).unwrap();
    for i in 0..5 {
        let phase = sheet::polar(&now.parts(i), 1).1;
        assert!(phase.min(1. - phase) < 1e-3, "cycle {i} begins at {phase}");
    }
    key(&mut a, "H")?;
    let now = own(&a).unwrap();
    let third = |i: usize| sheet::polar(&now.parts(i), 3).1;
    for i in 2..5 {
        let off = (third(i) - third(1)).rem_euclid(1.);
        assert!(off.min(1. - off) < 1e-3, "{off}");
    }
    // A harmonic by its bars, and the wave by its places.
    go(&mut a, 1, None);
    face(&mut a, Face::Level)?;
    keys(&mut a, "Home Right Right Right Right")?;
    assert_eq!(bench(&a).bar, 5);
    for _ in 0..10 {
        key(&mut a, "Up")?;
    }
    assert!(
        (a.tables_bars()[4].0 - 0.25).abs() < 0.02,
        "{:?}",
        a.tables_bars()[4]
    );
    face(&mut a, Face::Phase)?;
    for _ in 0..10 {
        key(&mut a, "Up")?;
    }
    assert!(
        (a.tables_bars()[4].1 - 0.25).abs() < 0.01,
        "{:?}",
        a.tables_bars()[4]
    );
    key(&mut a, "W")?;
    let b = a.desk.bench.as_mut().unwrap();
    (b.face, b.spot) = (Face::Wave, 0);
    for _ in 0..3 {
        key(&mut a, "Up")?;
    }
    let wave = a.tables_wave().unwrap();
    assert!((wave[0] - 0.3).abs() < 1e-3, "{}", wave[0]);
    // Both neighbours stay where they were.
    let sine = Own::sine("").unwrap().cycle(0);
    for i in [32, 2016] {
        assert!((wave[i] - sine[i]).abs() < 1e-3, "{i}");
    }
    Ok(())
}
#[test]
fn it_is_drawn_with_the_pointer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (place, mut a) in places_of(dir.path())? {
        see(&mut a);
        let frame = |a: &Studio, part| Frame::of(find(a, Action::Tables(part)));
        let spot = |f: Frame, x: f32, y: f32| (f.x + f.w * x, f.y + f.h * (1. - y));
        // A ramp over the whole cycle, in one step.
        let (f, from) = (frame(&a, Part::Wave), steps(&a));
        drag(&mut a, spot(f, 0., 0.), spot(f, 1., 1.))?;
        assert_eq!(steps(&a), from + 1, "{place:?}");
        let wave = a.tables_wave().context("No wave")?;
        assert_eq!(wave.len(), sheet::SIZE);
        for (i, x) in wave.iter().enumerate() {
            let want = i as f32 / 2047. * 2. - 1.;
            assert!((x - want).abs() < 0.01, "{place:?}: {x} for {want} at {i}");
        }
        // The first bars fall from left to right. Others stay.
        see(&mut a);
        let (f, was) = (frame(&a, Part::Level), a.tables_bars());
        drag(&mut a, spot(f, 0.001, 0.9), spot(f, 0.1, 0.2))?;
        let now = a.tables_bars();
        assert_eq!(steps(&a), from + 2);
        let first = &now[..12];
        assert!(first.windows(2).all(|w| w[0].0 > w[1].0), "{first:?}");
        // Too loud together, so all were turned down alike.
        let down = now[20].0 / was[20].0;
        assert!(down < 1., "{down}");
        for (a, b) in was.iter().zip(&now).skip(14) {
            assert!((a.0 * down - b.0).abs() < 1e-3, "{a:?} {b:?}");
        }
        // A phase, and the level of that harmonic stays.
        see(&mut a);
        let f = frame(&a, Part::Phase);
        let at = spot(f, 2.5 / BARS as f32, 0.75);
        drag(&mut a, at, at)?;
        let (level, phase) = a.tables_bars()[2];
        assert!((phase - 0.25).abs() < 0.03, "{phase}");
        // Cycles that are too loud are turned down whole, so what counts is how
        // loud it is beside another one.
        let (of, before) = (level / a.tables_bars()[3].0, now[2].0 / now[3].0);
        assert!((of - before).abs() < 1e-3 * before, "{of} {before}");
        // A right click silences one.
        see(&mut a);
        let (x, y) = spot(frame(&a, Part::Level), 2.5 / BARS as f32, 0.1);
        a.secondary(x, y)?;
        assert!(a.tables_bars()[2].0 < 1e-4);
        assert_eq!(steps(&a), from + 4);
        // A click in the row of cycles shows one, and with Shift it marks.
        give_rough(&mut a)?;
        see(&mut a);
        let h = find(&a, Action::Tables(Part::Strip));
        let cycle = |k: f32| (h.x + h.w * (k + 0.5) / 5., h.y + h.h / 2.);
        drag(&mut a, cycle(1.), cycle(1.))?;
        assert_eq!((bench(&a).at, bench(&a).mark), (1, None));
        hold(&mut a, "Shift");
        drag(&mut a, cycle(3.), cycle(3.))?;
        hold(&mut a, "");
        assert_eq!(bench(&a).range(), Some((1, 3)));
        click(&mut a, Action::Tables(Part::Do(Key::Fill(Fill::Crossfade))))?;
        assert_ne!(own(&a).unwrap(), rough());
        // Nothing behind the window is reached.
        let id = a.now.id;
        for x in (6..1440).step_by(31) {
            for y in (6..860).step_by(37) {
                let hit = a.hit(x as f32, y as f32).map(|h| h.action);
                assert!(matches!(hit, Some(Action::Tables(_))), "{hit:?} at {x} {y}");
            }
        }
        assert_eq!(a.now.id, id);
        click(&mut a, Action::Tables(Part::Do(Key::Close)))?;
        assert!(!a.milling());
    }
    Ok(())
}
#[test]
fn an_expression_is_typed_and_a_wrong_one_is_told() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    at_place(&mut a, Place::Parts)?;
    a.tables_open()?;
    keys(&mut a, "Shift+D Shift+D")?;
    key(&mut a, "E")?;
    assert!(a.desk.entry.is_some());
    let from = steps(&a);
    for wrong in ["sin(", "1/0", "nope(x)", "0"] {
        // Typing takes the place of the text that is offered.
        a.type_text(wrong)?;
        // It stays for another try, with the reason.
        let said = key(&mut a, "Enter");
        assert!(
            said.is_err() || a.desk.entry.is_some(),
            "{wrong}: {}",
            a.status
        );
        assert_eq!((steps(&a), own(&a)), (from, None), "{wrong}");
        if a.desk.entry.is_some() {
            key(&mut a, "Esc")?;
        }
        key(&mut a, "E")?;
    }
    a.type_text("sin(tau * x) * (1 - y) + saw(x) * y")?;
    key(&mut a, "Enter")?;
    let now = own(&a).context("No table")?;
    assert_eq!(
        (now.cycles(), now.size(), steps(&a)),
        (16, sheet::SIZE, from + 1)
    );
    assert!(levels(&now, 0)[1] < 1e-3 && levels(&now, 15)[1] > 0.2);
    assert!(a.milling());
    key(&mut a, "Ctrl+Z")?;
    assert_eq!(own(&a), None);
    Ok(())
}
/// Every table that comes with the program, in every place, and the list by
/// families.
#[test]
fn the_list_gives_every_table_to_every_place() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (place, mut a) in places_of(dir.path())? {
        settle(&mut a)?;
        face(&mut a, Face::Tables)?;
        let count = a.tables_list().len();
        assert_eq!(count, supply::ALL.len());
        // All of them in one place, and some in the others.
        let each = if place == Place::First { 1 } else { 13 };
        for k in (0..count).step_by(each) {
            a.desk.bench.as_mut().unwrap().choose(k);
            let name = a.tables_list()[k].about.name.clone();
            key(&mut a, "Enter")?;
            settle(&mut a)?;
            let now = own(&a).with_context(|| format!("{name} in {place:?}"))?;
            assert_eq!(Some(&now), supply::find(&name), "{place:?}");
            assert!(a.milling() && bench(&a).listing());
        }
        if place == Place::Parts {
            let p = patch(&a).unwrap();
            assert_eq!(p.get("osc.type"), Some(TABLED));
        }
        // By families, all of them together once.
        let mut seen = 0;
        for sort in supply::FAMILIES {
            while Bench::sorts()[bench(&a).sort] != sort {
                key(&mut a, "C")?;
            }
            let list = a.tables_list();
            assert!(list.iter().all(|i| i.about.category == sort));
            assert!(list.len() > 5, "{sort}");
            seen += list.len();
        }
        assert_eq!(seen, count);
        // A click is enough.
        while bench(&a).sort != 0 {
            key(&mut a, "Shift+C")?;
        }
        click(&mut a, Action::Tables(Part::Row(2)))?;
        settle(&mut a)?;
        assert_eq!(own(&a).unwrap().name, a.tables_list()[2].about.name);
    }
    Ok(())
}
#[test]
fn a_table_is_kept_under_a_name_and_used_elsewhere() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    at_place(&mut a, Place::First)?;
    a.tables_open()?;
    give_rough(&mut a)?;
    key(&mut a, "S")?;
    a.type_text("Gravel road")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(a.milling(), "the window is still there: {}", a.status);
    let folder = dir.path().join("data/trackcraft/library/Wavetable");
    let path = std::fs::read_dir(&folder)?
        .next()
        .context("No file")??
        .path();
    let head = session::preset::peek(&path)?;
    assert_eq!(head.kind, Kind::Table);
    assert!(!head.facts.picture.is_empty());
    for place in PLACES {
        let mut b = open(dir.path())?;
        at_place(&mut b, place)?;
        b.tables_choose()?;
        settle(&mut b)?;
        let list = b.tables_list();
        assert_eq!(list[0].about.name, "Gravel road", "{place:?}");
        key(&mut b, "Enter")?;
        settle(&mut b)?;
        assert_eq!(
            own(&b).context("No table")?.cycle(3),
            rough().cycle(3),
            "{place:?}"
        );
        key(&mut b, "C")?;
        assert_eq!(b.tables_list().len(), 1);
        // The browser puts it there without the window.
        key(&mut b, "Esc")?;
        b.perform(commands::index("edit.undo"))?;
        let goal = b.tables_here().context("No focus")?;
        b.browser_panel()?;
        settle(&mut b)?;
        search(&mut b, "Gravel road")?;
        key(&mut b, "Enter")?;
        settle(&mut b)?;
        let now = own_in(&b.now.session, goal).flatten();
        let now = now.with_context(|| format!("{place:?}: {}", b.status))?;
        assert_eq!(now.cycle(3), rough().cycle(3), "{place:?}");
    }
    // Where nothing reads a table, it gets a track of its own.
    let mut b = open(dir.path())?;
    b.action(Tab(Tab::Devices))?;
    b.browser_panel()?;
    settle(&mut b)?;
    search(&mut b, "Gravel road")?;
    let count = b.now.session.tracks.len();
    key(&mut b, "Enter")?;
    settle(&mut b)?;
    assert_eq!(b.now.session.tracks.len(), count + 1, "{}", b.status);
    let p = patch(&b).context("No instrument")?;
    assert_eq!((p.kind, p.get("osc2.level")), (Sound::Wavetable, Some(0.)));
    assert_eq!(p.waves[0].as_ref().unwrap().cycle(1), rough().cycle(1));
    Ok(())
}
/// A table in the browser is heard from its first cycle to its last.
#[test]
fn a_table_is_heard_swept() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.browser_panel()?;
    settle(&mut a)?;
    let name = supply::ALL[0].name;
    search(&mut a, name)?;
    let list = a.browser.catalogue();
    let mut all = list.items.iter();
    let item = all.find(|i| i.what == What::Preset(Kind::Table) && i.about.name == name);
    a.hear_item(item.context("Not in the library")?.clone())?;
    let show = a.browser.hear.made.take().context("Nothing made")??;
    let seconds = show.frames as f64 / RATE as f64;
    assert!((1. ..30.).contains(&seconds), "{seconds}");
    let sound = render(&show.session)?;
    let from = show.from as usize;
    // The last of it is what rings on behind the end of the small project.
    let heard = &sound[from..];
    assert!(heard.iter().any(|x| x.abs() > 0.05));
    // Its tone at the beginning is not that at the end.
    let hum = |part: &[f32]| -> f64 {
        let change = part
            .windows(2)
            .map(|w| f64::from(w[1] - w[0]).powi(2))
            .sum::<f64>();
        change / part.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>()
    };
    let n = heard.len();
    let (first, last) = (
        hum(&heard[n / 10..n / 5]),
        hum(&heard[n * 6 / 10..n * 7 / 10]),
    );
    assert!(
        first.max(last) > 1.2 * first.min(last),
        "{first} and {last}"
    );
    // The same from the window.
    let mut a = open(dir.path())?;
    at_place(&mut a, Place::Mover)?;
    a.tables_open()?;
    let said = key(&mut a, "L").err().map(|e| e.to_string());
    assert!(
        said.is_some() && a.browser.hear.made.is_none(),
        "{}",
        a.status
    );
    give_rough(&mut a)?;
    key(&mut a, "L")?;
    assert!(a.browser.hear.made.take().context("Nothing made")?.is_ok());
    Ok(())
}
/// Files and folders, dropped where a table is read.
#[test]
fn a_file_or_a_folder_is_dropped_where_a_table_is_read() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let one = file(dir.path(), "One.wav", 6, 2048)?;
    let folder = dir.path().join("Cycles");
    std::fs::create_dir(&folder)?;
    for k in [1, 2, 10] {
        file(&folder, &format!("Wave {k}.wav"), 1, 600 + k)?;
    }
    std::fs::write(folder.join("Broken.wav"), b"RIFF nothing of use")?;
    for place in PLACES {
        let mut a = open(dir.path())?;
        at_place(&mut a, place)?;
        if place == Place::Second {
            // By its settings on the first page, and not by the page of tables.
            a.midi.inst.page = 0;
        }
        see(&mut a);
        // Its settings, or the module itself.
        let goal = match place {
            Place::Second => {
                let g = a.tables_here().unwrap();
                let Goal::Oscillator(t, w, _) = g else {
                    unreachable!()
                };
                Goal::Oscillator(t, w, 1)
            }
            _ => a.tables_here().context("No focus")?,
        };
        let mut spots = a.hits.iter().map(|h| middle(*h)).collect::<Vec<_>>();
        if let Place::Module(_) = place {
            let p = a.patch_now()?;
            let at = patch::places(p)[0];
            let (x, y) = (
                at[0] as f32 * patch::GRID + 30.,
                at[1] as f32 * patch::GRID + 8.,
            );
            spots.push(a.patch.screen(x, y));
        }
        let over = |a: &Studio, p: &(f32, f32)| a.waves_under(p.0, p.1).map(|u| u.0) == Some(goal);
        let at = spots.iter().rev().find(|p| over(&a, p));
        let (x, y) = *at.with_context(|| format!("{place:?} is nowhere"))?;
        let tracks = a.now.session.tracks.len();
        a.window_drop(x, y, &one)?;
        let now = own_in(&a.now.session, goal).flatten().cloned();
        let now = now.with_context(|| format!("{place:?}: {}", a.status))?;
        assert_eq!((now.cycles(), now.size()), (6, 2048), "{place:?}");
        assert!(
            a.status.contains("6 cycles of 2048 samples"),
            "{}",
            a.status
        );
        see(&mut a);
        a.window_drop(x, y, &folder)?;
        let now = own_in(&a.now.session, goal).flatten().context("No table")?;
        assert_eq!(now.cycles(), 3, "{place:?}: {}", a.status);
        let said = "from 3 files of the folder, 1 file could not be read";
        assert!(a.status.contains(said), "{place:?}: {}", a.status);
        assert_eq!(a.now.session.tracks.len(), tracks);
        key(&mut a, "Ctrl+Z")?;
        let now = own_in(&a.now.session, goal).flatten().context("No table")?;
        assert_eq!(now.cycles(), 6);
        // Nothing is remembered for the next file.
        assert!(!a.midi.inst.waves.recalls(), "{place:?}");
    }
    Ok(())
}
/// Dragged out of the browser, a table and a sound land on the oscillator, and
/// a table on a track goes to its instrument.
#[test]
fn a_result_is_dragged_onto_an_oscillator() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    at_place(&mut a, Place::First)?;
    let track = a.now.track;
    a.midi.inst.page = 0;
    a.browser_panel()?;
    settle(&mut a)?;
    let name = supply::ALL[9].name;
    search(&mut a, name)?;
    see(&mut a);
    let goal = Goal::Oscillator(track, Default::default(), 1);
    let all: Vec<_> = a.hits.iter().map(|h| middle(*h)).collect();
    let to = all
        .into_iter()
        .find(|p| a.waves_under(p.0, p.1).is_some_and(|u| u.0 == goal));
    let to = to.context("The second oscillator is nowhere")?;
    let row = a.browser.at - a.browser.top;
    let from = middle(find(&a, Action::Library(browser::Part::Row(row as u16))));
    a.press(from.0, from.1)?;
    a.motion(from.0 - 20., from.1);
    a.motion(to.0, to.1);
    see(&mut a);
    a.release()?;
    settle(&mut a)?;
    let now = own_in(&a.now.session, goal).flatten();
    assert_eq!(now, supply::find(name), "{}", a.status);
    assert!(a.status.contains("oscillator 2"), "{}", a.status);
    Ok(())
}
/// A project with a table of its own, saved and collected, moved to another
/// folder and opened there without the file that it came from.
#[test]
fn a_project_takes_its_tables_along() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let from = dir.path().join("From");
    std::fs::create_dir(&from)?;
    let one = file(&from, "One.wav", 6, 2048)?;
    for place in PLACES {
        let mut a = open(dir.path())?;
        at_place(&mut a, place)?;
        let goal = a.tables_here().context("No focus")?;
        a.waves_file(goal, &one)?;
        let want = own_in(&a.now.session, goal).flatten().cloned();
        assert!(want.is_some());
        let here = from.join("Song.tcs");
        a.now.session.save(&here, true)?;
        // A collected copy is read back and compared by the program itself.
        a.shelf.root = Some(from.clone());
        a.collect("Whole")?;
        let begun = Instant::now();
        while a.busy() {
            ensure!(begun.elapsed() < Duration::from_secs(60), "Timed out");
            std::thread::sleep(Duration::from_millis(2));
            a.tick()?;
        }
        assert!(
            a.status.starts_with("Collected and checked"),
            "{}",
            a.status
        );
        let there = dir.path().join(format!("To {place:?}"));
        std::fs::create_dir(&there)?;
        for (k, old) in [here, from.join("Skia/Whole.tcs")].into_iter().enumerate() {
            let moved = there.join(format!("Song {k}.tcs"));
            std::fs::rename(&old, &moved)?;
            let again = Session::open(&moved)?;
            assert!(own_in(&again, goal).flatten().cloned() == want, "{place:?}");
        }
    }
    Ok(())
}
/// The cycles may be lost in the file. The table keeps its name, which the
/// pages say, and what reads it plays its built-in table.
#[test]
fn a_damaged_table_is_named_and_a_built_in_one_plays() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for place in [Place::First, Place::Parts] {
        let mut a = open(dir.path())?;
        at_place(&mut a, place)?;
        if place == Place::Parts {
            let before = a.now.session.tracks[a.now.track].clone();
            let lane = &mut a.now.session.tracks[a.now.track].lane;
            let p = lane.sequence.as_mut().unwrap().patch.as_mut().unwrap();
            p.set("osc.type", TABLED);
            a.now.session.reprint(a.now.track, &before)?;
        }
        let built_in = render(&a.now.session)?;
        assert!(built_in.iter().any(|x| x.abs() > 0.1));
        let goal = a.tables_here().context("No focus")?;
        // The first cycle of the rough one is a sine, as the built-in one has.
        let other = rough().without(0)?;
        own_set(&mut a.now.session, goal, Some(other.clone()))?;
        assert!(render(&a.now.session)? != built_in, "{place:?}");
        own_set(&mut a.now.session, goal, Some(other.broken()))?;
        assert!(render(&a.now.session)? == built_in, "{place:?}");
        a.tables_open()?;
        let said = a.tables_point().unwrap();
        assert!(
            said.contains("Rough is damaged") && said.contains("built-in"),
            "{said}"
        );
        see(&mut a);
        assert!(key(&mut a, "S").is_err());
        // It can be replaced.
        key(&mut a, "W")?;
        assert_eq!(own(&a).unwrap().cycles(), 1);
    }
    Ok(())
}
/// An undo or another window may take away what the window is about.
#[test]
fn the_window_closes_with_what_it_is_about() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (place, mut a) in places_of(dir.path())? {
        give_rough(&mut a)?;
        a.desk.bench.as_mut().unwrap().at = 4;
        key(&mut a, "Ctrl+Z")?;
        see(&mut a);
        key(&mut a, "Tab")?;
        assert_eq!(bench(&a).at, 0, "{place:?}");
        a.now.session.tracks.clear();
        a.tidy();
        see(&mut a);
        assert!(!a.milling(), "{place:?}");
        assert_ne!(a.layers()[0], commands::Context::Bench);
    }
    Ok(())
}
/// What the help says an expression can use is what it can.
#[test]
fn the_help_names_every_function() {
    use crate::audio::wavetable::formula::{FUNCTIONS, NAMES};
    let text = include_str!("../help/en/sound.txt");
    let from = text.find("## From an expression").unwrap();
    let text = &text[from..][..text[from..].find("## From a clip").unwrap()];
    let words: Vec<&str> = text.split(|c: char| !c.is_ascii_alphabetic()).collect();
    for name in FUNCTIONS.iter().map(|f| f.0).chain(NAMES) {
        assert!(words.contains(&name), "{name}");
    }
}
#[test]
fn nothing_without_a_table_opens_the_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.action(Tab(Tab::Devices))?;
    assert!(a.tables_open().is_err());
    instrument(&mut a, Sound::Fm)?;
    assert_eq!(a.tables_refusal(), Some(NONE));
    at_place(&mut a, Place::Module(Node::Noise))?;
    assert!(a.tables_open().is_err() && !a.milling());
    Ok(())
}
/// Tools and selections are about the project behind the window. They wait, by
/// key and in the command palette, and the help is about the window.
#[test]
fn tools_and_hints_of_what_is_behind_it_wait() -> Result<()> {
    use super::super::tools::{Editor, Tool};
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    at_place(&mut a, Place::First)?;
    a.tool_pick(Editor::Arrange, Tool::Knife)?;
    click(&mut a, Action::Tool(0))?;
    go_on(&mut a)?;
    a.desk.help.keyed = true;
    assert!(a.help_focus().is_some());
    a.perform(commands::index("table.edit"))?;
    see(&mut a);
    assert!(a.milling());
    assert_eq!(a.help_focus(), None);
    let (id, clips) = (a.now.id, a.arrange.clips.clone());
    for (i, c) in commands::registry().list.iter().enumerate() {
        let tool = c.id.starts_with("tool.");
        if !tool && !["select.track", "select.to-end", "select.invert"].contains(&&*c.id) {
            continue;
        }
        let why = a.blocked_in(i, &a.layers());
        assert!(why.is_some_and(|w| w.contains("wavetable window")), "{}", c.id);
        let _ = a.perform(i);
        assert!(a.milling(), "{}", c.id);
    }
    assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Knife));
    assert!(a.now.id == id && a.arrange.clips == clips);
    key(&mut a, "Esc")?;
    see(&mut a);
    assert!(a.blocked_in(commands::index("select.track"), &a.layers()).is_none());
    Ok(())
}
