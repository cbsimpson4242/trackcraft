// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    preset::{rack::Which, Kind, Preset},
    query::{run, Ask, Finder, FAVOURITES, RECENT},
    scan::Places,
    *,
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

fn entry(name: &str, what: What, tell: impl FnOnce(&mut Item)) -> Item {
    let mut i = Item::new(
        format!("{}{name}", scan::OWN),
        Origin::File(PathBuf::from(format!("/path/to/{name}"))),
        what,
        About::named(name),
    );
    tell(&mut i);
    i.settle();
    i
}
fn known() -> Arc<Catalogue> {
    let device = What::Preset(Kind::Device);
    let voice = What::Preset(Kind::Instrument);
    let mut items = vec![
        entry("Warm echo", device, |i| {
            i.about.category = "Delay".into();
            i.about.tags = vec!["dub".into(), "warm".into()];
            i.about.creator = "Alex".into();
            i.about.rating = 4;
            i.about.date = "2026-02-01".into();
            i.devices = vec!["Delay".into()];
        }),
        entry("Dub hall", device, |i| {
            i.about.category = "Reverb".into();
            i.about.tags = vec!["dub".into(), "dark".into()];
            i.about.creator = "Kim".into();
            i.about.rating = 5;
            i.about.date = "2026-03-01".into();
            i.devices = vec!["Reverb".into()];
            (i.uses, i.used) = (7, 100);
        }),
        entry("Round bass", voice, |i| {
            i.about.category = "Bass".into();
            i.about.tags = vec!["warm".into()];
            i.about.creator = "Kim".into();
            i.about.comment = "Goes well with a slow echo".into();
            i.about.date = "2026-01-01".into();
            i.devices = vec!["Polysynth".into()];
            i.favourite = true;
        }),
        entry("Drum loop 120", What::Sample, |i| {
            i.about.category = "Drums".into();
            i.about.tempo = 120.;
            (i.uses, i.used) = (2, 200);
        }),
        entry("Bass loop", What::Sample, |i| {
            i.about.category = "Bass".into();
            (i.about.tempo, i.about.key) = (90., "A minor".into());
        }),
    ];
    items.sort_by(|a, b| a.small_name().cmp(b.small_name()));
    Arc::new(Catalogue {
        items: items.into_iter().map(Arc::new).collect(),
        ..Catalogue::default()
    })
}
fn names(f: &Found) -> Vec<&str> {
    let all = 0..f.len();
    all.map(|i| f.item(i).unwrap().about.name.as_str())
        .collect()
}
fn ask(filter: &Filter, order: Order, book: &[Collection]) -> Vec<String> {
    let found = run(&known(), filter, order, book);
    names(&found).into_iter().map(String::from).collect()
}

#[test]
fn a_search_looks_at_every_text_and_filters_combine() {
    let words = |text: &str| Filter {
        text: text.into(),
        ..Filter::default()
    };
    let by_match = |text| ask(&words(text), Order::Match, &[]);
    // Names come before other texts, and those that begin with the word first.
    assert_eq!(by_match("echo"), ["Warm echo", "Round bass"]);
    assert_eq!(by_match("bass"), ["Bass loop", "Round bass"]);
    assert_eq!(by_match("BASS kim"), ["Round bass"], "all words, any place");
    assert_eq!(by_match("dub"), ["Dub hall", "Warm echo"]);
    assert_eq!(by_match("polysynth"), ["Round bass"], "devices");
    assert!(by_match("nothing like it").is_empty());

    let mut f = Filter::default();
    f.toggle(Facet::Tag, "warm");
    assert_eq!(ask(&f, Order::Name, &[]), ["Round bass", "Warm echo"]);
    f.toggle(Facet::Tag, "dub");
    assert_eq!(ask(&f, Order::Name, &[]), ["Warm echo"], "every tag");
    f = Filter::default();
    f.toggle(Facet::Category, "Bass");
    f.toggle(Facet::Category, "Reverb");
    let any = ["Bass loop", "Dub hall", "Round bass"];
    assert_eq!(ask(&f, Order::Name, &[]), any, "any category");
    f.toggle(Facet::Creator, "Kim");
    assert_eq!(ask(&f, Order::Name, &[]), ["Dub hall", "Round bass"]);
    f.toggle(Facet::Kind, "Sound device");
    assert_eq!(ask(&f, Order::Name, &[]), ["Dub hall"]);
    f.toggle(Facet::Rating, "5 stars");
    f.toggle(Facet::Device, "Reverb");
    f.toggle(Facet::Source, "My library");
    f.toggle(Facet::Collection, RECENT);
    f.text = "hall".into();
    assert_eq!(ask(&f, Order::Name, &[]), ["Dub hall"]);
    f.toggle(Facet::Collection, FAVOURITES);
    assert_eq!(ask(&f, Order::Name, &[]), ["Dub hall"], "any collection");
    f.toggle(Facet::Collection, RECENT);
    assert!(ask(&f, Order::Name, &[]).is_empty());
    // Letting go of everything ends where it began.
    for facet in Facet::ALL {
        f.chosen(facet).iter().for_each(|n| f.toggle(facet, n));
    }
    f.text.clear();
    assert!(f.is_empty());

    f.toggle(Facet::Tempo, "115 to 129");
    assert_eq!(ask(&f, Order::Name, &[]), ["Drum loop 120"]);
    f = Filter::default();
    f.toggle(Facet::Key, "A minor");
    assert_eq!(ask(&f, Order::Name, &[]), ["Bass loop"]);
}

#[test]
fn results_are_sorted_and_columns_say_what_is_left() {
    let all = Filter::default();
    let first = |order| ask(&all, order, &[])[0].clone();
    assert_eq!(first(Order::Name), "Bass loop");
    assert_eq!(first(Order::Date), "Dub hall");
    assert_eq!(first(Order::Rating), "Dub hall");
    assert_eq!(first(Order::Uses), "Dub hall");
    assert_eq!(first(Order::Recent), "Drum loop 120");

    let mut f = Filter::default();
    f.toggle(Facet::Creator, "Kim");
    let found = run(&known(), &f, Order::Name, &[]);
    let has = |of, name: &str| {
        let all = found.facet(of).iter().find(|x| x.0 == name);
        all.map(|x| x.1)
    };
    // The column itself still offers the others.
    assert_eq!(has(Facet::Creator, "Alex"), Some(1));
    assert_eq!(has(Facet::Creator, "Kim"), Some(2));
    // The other columns only what goes with it.
    assert_eq!(has(Facet::Category, "Delay"), None);
    assert_eq!(has(Facet::Category, "Reverb"), Some(1));
    assert_eq!(has(Facet::Tag, "dub"), Some(1));
    assert_eq!(has(Facet::Rating, "4 stars or more"), Some(1));
    // What is chosen can always be let go of.
    f.text = "drum".into();
    let found = run(&known(), &f, Order::Name, &[]);
    assert!(found.is_empty());
    assert!(found.facet(Facet::Creator).contains(&("Kim".into(), 0)));
}

#[test]
fn collections_are_picked_by_hand_or_found_by_a_search() {
    let mut book = Book::default();
    book.collect("Picked", None).unwrap();
    let id = format!("{}Warm echo", scan::OWN);
    book.collections[0].items.insert(id.clone());
    let warm = Filter {
        tags: vec!["warm".into()],
        ..Filter::default()
    };
    book.collect("All that is warm", Some(warm)).unwrap();
    assert!(book.collect("Picked", None).is_err(), "names are unique");
    let inside = |name: &str, book: &Book| {
        let mut f = Filter::default();
        f.toggle(Facet::Collection, name);
        ask(&f, Order::Name, &book.collections)
    };
    assert_eq!(inside("Picked", &book), ["Warm echo"]);
    let smart = ["Round bass", "Warm echo"];
    assert_eq!(inside("All that is warm", &book), smart);
    // One may look into another, and even into itself without an end.
    let mut round = Filter::default();
    round.toggle(Facet::Collection, "All that is warm");
    round.toggle(Facet::Creator, "Kim");
    book.collect("Warm by Kim", Some(round)).unwrap();
    assert_eq!(inside("Warm by Kim", &book), ["Round bass"]);
    let mut circle = Filter::default();
    circle.toggle(Facet::Collection, "Circle");
    book.collect("Circle", Some(circle)).unwrap();
    assert!(inside("Circle", &book).is_empty());
    let found = run(&known(), &Filter::default(), Order::Name, &book.collections);
    let counts: Vec<_> = found.facet(Facet::Collection).to_vec();
    assert!(counts.contains(&("All that is warm".into(), 2)));
    assert!(counts.contains(&("Picked".into(), 1)));

    // It keeps what a later version has written.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    book.mark(&id).favourite = true;
    book.save(&path).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    json["shared"] = 5.into();
    json["marks"][&id]["shelf"] = "upper".into();
    json["collections"][0]["search"]["loudness"] = 3.into();
    fs::write(&path, json.to_string()).unwrap();
    let again = Book::load(&path).unwrap();
    again.save(&path).unwrap();
    let kept: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(kept, json);
    // A file moves with its notes.
    book.renamed(&id, "library:Other");
    assert!(book.marks["library:Other"].favourite);
    assert!(book
        .collection("Picked")
        .unwrap()
        .items
        .contains("library:Other"));
    // Nobody writes over what cannot be read.
    fs::write(&path, "{").unwrap();
    assert!(Book::load(&path).is_err());
}

#[test]
fn the_factory_has_every_device_and_all_of_it_can_be_used() {
    let all = factory::all();
    let ids: HashSet<&str> = all.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids.len(), all.len(), "two things under one name");
    let plain = all.iter().filter(|i| i.what == What::Device).count();
    let devices = crate::audio::sound::Kind::ALL.len()
        + crate::audio::instruments::Kind::ALL.len()
        + notefx::Kind::ALL.len()
        + crate::audio::modulation::Kind::ALL.len()
        + crate::session::rig::Kind::ALL.len();
    assert_eq!(plain, devices, "every kind once");
    for i in &all {
        let Origin::Factory(thing) = i.origin else {
            panic!("{} is not of the factory", i.id);
        };
        let content = thing
            .content()
            .unwrap_or_else(|e| panic!("{}: {e:#}", i.id));
        // A drawn curve is a picture and no device, and so is a wavetable.
        use preset::Content as C;
        let drawn = matches!(content, C::Shape(_) | C::Table(_));
        assert!(!i.about.name.is_empty(), "{}", i.id);
        assert_eq!(i.devices.is_empty(), drawn, "{}", i.id);
        assert_eq!(i.facts.picture.is_empty(), !drawn, "{}", i.id);
        let kind = content.kind();
        if i.what != What::Device {
            assert_eq!(i.what, What::Preset(kind), "{}", i.id);
        }
        let category = i.about.category.as_str();
        let known = category.is_empty() || kind.categories().contains(&category);
        assert!(known, "{}: {category} is no category of {kind:?}", i.id);
        // What it says to be is there.
        let part = content.rack().cloned().map(|r| r.only(thing.which()));
        if !drawn && !matches!(thing.which(), Which::Pad(_)) {
            assert!(!part.unwrap().unwrap().is_empty(), "{}", i.id);
        }
        let mut file = vec![];
        let preset = Preset::new(i.about.clone(), &content).unwrap();
        preset.write_to(&mut file).unwrap();
        let back = Preset::read_from(&mut file.as_slice()).unwrap();
        let (_, unknown) = back.content().unwrap();
        assert!(unknown.is_empty(), "{}: {unknown:?}", i.id);
    }
}

fn echo(name: &str) -> Vec<u8> {
    let kind = crate::audio::sound::Kind::Echo;
    let content = factory::Thing::Module(kind, None).content().unwrap();
    let mut about = About::named(name);
    about.tags = vec!["made here".into()];
    let mut out = vec![];
    Preset::new(about, &content)
        .unwrap()
        .write_to(&mut out)
        .unwrap();
    out
}
fn places(own: &Path, cache: &Path) -> Places {
    Places {
        own: Some(own.into()),
        more: vec![],
        cache: Some(cache.into()),
        plugins: false,
    }
}
/// Wait until the library is as it should be.
fn wait(l: &Library, what: &str, ok: impl Fn(&Catalogue) -> bool) -> Arc<Catalogue> {
    let begun = Instant::now();
    loop {
        let c = l.catalogue();
        if ok(&c) {
            return c;
        }
        assert!(begun.elapsed() < Duration::from_secs(60), "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn has(c: &Catalogue, name: &str) -> bool {
    c.items
        .iter()
        .any(|i| i.about.name == name && i.path().is_some())
}
fn wave(path: &Path, rate: u32, seconds: f64, tone: impl Fn(f64) -> f64) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..(seconds * f64::from(rate)) as u32 {
        let x = tone(f64::from(i) / f64::from(rate));
        out.write_sample((x * 30_000.) as i16).unwrap();
    }
    out.finalize().unwrap();
}

#[test]
fn files_are_found_and_followed_while_they_change() {
    let dir = tempfile::tempdir().unwrap();
    let (own, cache) = (dir.path().join("own"), dir.path().join("cache/index"));
    fs::create_dir_all(own.join("Deep/er")).unwrap();
    fs::write(own.join("Deep/er/one.tcpreset"), echo("First")).unwrap();
    fs::write(own.join("broken.tcpreset"), "{}").unwrap();
    fs::write(own.join(".hidden.tcpreset"), echo("Hidden")).unwrap();
    fs::write(own.join("notes.txt"), "no").unwrap();
    std::os::unix::fs::symlink(&own, own.join("Deep/circle")).unwrap();
    let mut book = Book::default();
    let id = "library:Deep/er/one.tcpreset";
    book.mark(id).favourite = true;
    let l = Library::open(places(&own, &cache), Arc::new(book.clone()));
    let c = wait(&l, "read", |c| !c.busy && c.files == 2);
    assert!(!has(&c, "Hidden"));
    let first = c.get(id).unwrap();
    assert!(first.favourite && first.trouble.is_none());
    assert_eq!(first.what, What::Preset(Kind::Device));
    assert_eq!(first.devices, ["Echo"]);
    assert_eq!(first.about.tags, ["made here"]);
    let broken = c.get("library:broken.tcpreset").unwrap();
    assert_eq!(broken.trouble.as_deref(), Some("Not a preset, or damaged"));

    // New, in a new folder.
    fs::create_dir_all(own.join("New/one")).unwrap();
    fs::write(own.join("New/one/two.tcpreset"), echo("Second")).unwrap();
    wait(&l, "found", |c| has(c, "Second"));
    // Written over in its place, which its folder does not tell.
    let mut file = fs::OpenOptions::new();
    let file = file
        .write(true)
        .truncate(true)
        .open(own.join("New/one/two.tcpreset"));
    file.unwrap().write_all(&echo("Second, again")).unwrap();
    let c = wait(&l, "read again", |c| has(c, "Second, again"));
    assert!(!has(&c, "Second"));
    // Renamed and removed.
    fs::rename(own.join("New"), own.join("Moved")).unwrap();
    wait(&l, "moved", |c| {
        c.get("library:Moved/one/two.tcpreset").is_some()
    });
    let c = wait(&l, "gone", |c| {
        c.get("library:New/one/two.tcpreset").is_none()
    });
    assert_eq!(c.files, 3);
    fs::remove_dir_all(own.join("Moved")).unwrap();
    wait(&l, "removed", |c| c.files == 2);
    // What the program itself writes is there at once.
    let own_file = own.join("third.tcpreset");
    fs::write(&own_file, echo("Third")).unwrap();
    l.look(vec![own_file]);
    wait(&l, "told", |c| has(c, "Third"));
    // New notes, and another folder.
    book.mark(id).favourite = false;
    book.mark("library:third.tcpreset").uses = 3;
    l.book(Arc::new(book));
    let c = wait(&l, "noted", |c| !c.get(id).unwrap().favourite);
    assert_eq!(c.get("library:third.tcpreset").unwrap().uses, 3);
    let more = dir.path().join("more");
    fs::create_dir(&more).unwrap();
    fs::write(more.join("four.tcpreset"), echo("Fourth")).unwrap();
    let mut p = places(&own, &cache);
    p.more.push(more.clone());
    l.places(p);
    let c = wait(&l, "added", |c| {
        !c.busy && has(c, "Fourth") && has(c, "First")
    });
    let i = c.items.iter().find(|i| i.about.name == "Fourth").unwrap();
    assert_eq!(i.place(), "Other folders");
    drop(l);

    // The cache is a help that nobody needs.
    let read = |cache: &Path| {
        let l = Library::open(places(&own, cache), Arc::default());
        wait(&l, "opened", |c| {
            !c.busy && has(c, "First") && has(c, "Third")
        });
    };
    read(&cache);
    fs::write(&cache, "nonsense\n{").unwrap();
    read(&cache);
    fs::remove_file(&cache).unwrap();
    read(&cache);
    // A folder that is not there is not made either.
    let none = dir.path().join("none");
    let l = Library::open(places(&none, &dir.path().join("c2")), Arc::default());
    let c = wait(&l, "empty", |c| !c.busy);
    assert_eq!((c.files, c.skipped), (0, 0));
    assert!(!none.exists());
    assert_eq!(c.items.len(), factory::all().len());
}

#[test]
fn samples_tell_their_length_tempo_and_key() {
    use std::f64::consts::TAU;
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    fs::create_dir(&own).unwrap();
    let tone = |hz: f64| move |t: f64| (t * hz * TAU).sin() * (-t).exp() * 0.8;
    wave(&own.join("note.wav"), 44_100, 1.5, tone(220.));
    // Eight strokes at 120 beats a minute.
    let click = |t: f64| {
        let t = t % 0.5;
        // Noise, which has no pitch.
        let noise = (t * 48_000.).round() * 0.618_034 * 7919.;
        (noise.sin() * 43_758.547).fract() * (-t * 40.).exp() * 0.9
    };
    wave(&own.join("loop.wav"), 48_000, 4., click);
    let l = Library::open(places(&own, &dir.path().join("c")), Arc::default());
    let heard = |c: &Catalogue| {
        let get = |n: &str| c.get(&format!("library:{n}.wav")).cloned();
        let (note, beat) = (get("note")?, get("loop")?);
        (!note.about.key.is_empty() && beat.about.tempo > 0.).then_some((note, beat))
    };
    let c = wait(&l, "heard", |c| heard(c).is_some());
    let (note, beat) = heard(&c).unwrap();
    let sound = note.sound.unwrap();
    assert_eq!((sound.rate, sound.channels, sound.bits), (44_100, 1, 16));
    assert!((note.facts.seconds - 1.5).abs() < 0.01);
    assert_eq!((note.about.key.as_str(), note.about.tempo), ("A", 0.));
    assert!(
        (beat.about.tempo - 120.).abs() < 0.5,
        "{}",
        beat.about.tempo
    );
    assert!(beat.about.key.is_empty());
}

/// The time that a first look at 100,000 files may take, a second start with
/// the cache, and one search.
const FIRST: Duration = Duration::from_secs(60);
const SECOND: Duration = Duration::from_secs(30);
const SEARCH: Duration = Duration::from_secs(2);
#[test]
fn a_hundred_thousand_files_are_no_trouble() {
    // Other tests start plug-ins meanwhile. Each start copies the page tables of
    // this process, which stops all of its threads for longer than is allowed
    // here once a thousand tests have filled the memory. So the measurement has
    // a process for itself.
    const ALONE: &str = "TRACKCRAFT_TEST_ALONE";
    if std::env::var_os(ALONE).is_none() {
        let (_, here) = module_path!().split_once("::").unwrap();
        let name = format!("{here}::a_hundred_thousand_files_are_no_trouble");
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--include-ignored", "--nocapture"])
            .env(ALONE, "yes")
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&run.stdout);
        println!("{told}{}", String::from_utf8_lossy(&run.stderr));
        assert!(run.status.success() && told.contains("1 passed"));
        return;
    }
    const FILES: usize = 100_000;
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    let text = String::from_utf8(echo("Number 0000000")).unwrap();
    for n in 0..FILES {
        let folder = own.join(format!("{:03}", n / 500));
        if n % 500 == 0 {
            fs::create_dir_all(&folder).unwrap();
        }
        let one = text.replacen("0000000", &format!("{n:07}"), 1);
        fs::write(folder.join(format!("{n}.tcpreset")), one).unwrap();
    }
    // This is what the thread that draws does all the time.
    let watch = |l: &Library, what: &str| {
        let begun = Instant::now();
        let mut asked = vec![];
        loop {
            let at = crate::audio::pace::Watch::start();
            let c = l.catalogue();
            asked.push(at.elapsed());
            if !c.busy && c.files == FILES {
                asked.sort();
                // A busy computer can stop this thread anywhere, now and then.
                // Waiting for the other one would show each time it has news.
                let (often, longest) = (asked[asked.len() * 98 / 100], asked[asked.len() - 1]);
                println!(
                    "{what}: {:?}, asked {} times in {often:?}, at most {longest:?}",
                    begun.elapsed(),
                    asked.len()
                );
                assert!(often < Duration::from_millis(1), "{often:?}");
                assert!(longest < Duration::from_millis(250), "{longest:?}");
                return (begun.elapsed(), c);
            }
            assert!(begun.elapsed() < FIRST * 2, "{} of {FILES}", c.files);
            drop(c);
            std::thread::sleep(Duration::from_millis(4));
        }
    };
    let cache = dir.path().join("cache");
    let l = Library::open(places(&own, &cache), Arc::default());
    let (took, c) = watch(&l, "first");
    assert!(took < FIRST, "{took:?}");
    let finder = Finder::default();
    let filter = Filter {
        text: "number 77".into(),
        tags: vec!["made here".into()],
        ..Filter::default()
    };
    let (begun, typing) = (Instant::now(), crate::audio::pace::Watch::start());
    for number in 1..=20 {
        // As if somebody types.
        finder.ask(Ask {
            number,
            from: c.clone(),
            filter: filter.clone(),
            order: Order::Match,
            book: Arc::default(),
        });
    }
    let asked = typing.elapsed();
    let found = loop {
        if let Some(f) = finder.answer().filter(|f| f.number == 20) {
            break f;
        }
        assert!(begun.elapsed() < SEARCH * 2);
        std::thread::sleep(Duration::from_millis(1));
    };
    println!("search: {:?}, {} found", begun.elapsed(), found.len());
    assert!(begun.elapsed() < SEARCH && asked < Duration::from_millis(20));
    assert!(found.len() > 1000 && found.len() < FILES);
    drop(l);
    let wait = Instant::now();
    while !cache.exists() && wait.elapsed() < FIRST {
        std::thread::sleep(Duration::from_millis(20));
    }
    let l = Library::open(places(&own, &cache), Arc::default());
    let (took, _) = watch(&l, "with the cache");
    assert!(took < SECOND, "{took:?}");
}

#[test]
fn days_and_file_names() {
    assert_eq!(day(0), "1970-01-01");
    assert_eq!(day(951_782_400), "2000-02-29");
    assert_eq!(day(1_798_761_599), "2026-12-31");
    assert_eq!(plain(" A/B: \"loud\" "), "A B loud");
    assert_eq!(plain("..."), "Preset");
    assert_eq!(plain("Grün & 音"), "Grün & 音");
}
