// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::studio::{controls::Sheet, shell_tests::{self, see}, wires::tests::{desk, track}};
use crate::audio::automation::{self as auto, Owner};

#[test]
fn the_desktop_says_which_language_it_wants() {
    let of = |all: &[(&str, &str)]| {
        wanted(|n| all.iter().find(|(k, _)| *k == n).map(|(_, v)| v.to_string()))
    };
    let none: Vec<String> = vec![];
    assert_eq!(of(&[]), none);
    assert_eq!(of(&[("LANG", "C.UTF-8"), ("LANGUAGE", "de")]), none);
    assert_eq!(of(&[("LANG", "en_GB.UTF-8")]), none);
    assert_eq!(of(&[("LANG", "de_AT.UTF-8")]), ["de-at"]);
    assert_eq!(of(&[("LANG", "de_DE"), ("LC_ALL", ""), ("LC_MESSAGES", "es_MX@euro")]), ["es-mx"]);
    assert_eq!(of(&[("LANG", "de_DE.UTF-8"), ("LANGUAGE", "fr:es:en:it")]), ["fr", "es"]);
    assert!(suits("de", "de-at") && suits("de", "de") && suits("pt-BR", "pt-br"));
    assert!(!suits("pt-BR", "pt-pt") && !suits("de", "den"));
}

/// The program with a folder for settings and languages, on this thread alone
/// in whatever language it is told to speak.
fn at(dir: &Path, what: impl FnOnce(&mut Studio) -> Result<()>) -> Result<()> {
    lang::speaking(None, || {
        let mut a = Studio::from_session(super::super::demo()?, "Demo".into());
        a.load_settings(Some(dir.join("settings.json")));
        what(&mut a)
    })
}
/// Every text that a window draws now.
fn texts(a: &mut Studio) -> Vec<String> {
    crate::paint::marks::watch();
    see(a);
    let all = crate::paint::marks::taken().into_iter();
    all.filter_map(|m| match m {
        crate::paint::marks::Mark::Text { text, .. } => Some(text),
        _ => None,
    })
    .collect()
}
fn choose(a: &mut Studio, name: &str) -> Result<()> {
    a.languages_show()?;
    let n = a.languages_all().iter().position(|l| l == name).context("no such language")?;
    a.languages_run(Scope::Languages, n)?;
    a.desk.palette = None;
    Ok(())
}
fn saved(s: &Session) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    s.save(&path, false)?;
    Ok(std::fs::read(path)?)
}
const EACH: [&str; 3] = ["Deutsch", "Español", ""];

#[test]
fn the_setting_goes_through_every_language_and_is_kept() -> Result<()> {
    let dir = tempfile::tempdir()?;
    at(dir.path(), |a| {
        // Whoever starts for the first time gets what the desktop speaks.
        assert_eq!(a.prefs.set.language, SYSTEM);
        assert_eq!(a.languages_all(), [SYSTEM, "", "Deutsch", "Español"]);
        choose(a, "")?;
        let english = texts(a);
        a.language_step(1)?;
        assert_eq!(a.prefs.set.language, "Deutsch");
        assert_eq!(a.status.text(), "Sprache: Deutsch");
        assert_eq!(a.language_name(), "Deutsch");
        assert_eq!(lang::now().unwrap().code, "de");
        assert_ne!(texts(a), english);
        a.language_step(1)?;
        assert_eq!(lang::now().unwrap().code, "es");
        a.language_step(1)?;
        assert!(a.prefs.set.language == SYSTEM && lang::now().is_none());
        a.language_step(1)?;
        assert_eq!(a.language_name(), "English");
        assert_eq!(texts(a).len(), english.len());
        // The list says how whole each one is.
        choose(a, "Deutsch")?;
        let all = a.languages_entries(Scope::Languages);
        assert_eq!(all.len(), 4);
        assert_eq!(all[2].category, say("In use"));
        let share = lang::now().unwrap().report.percent();
        // German has a space before the sign.
        let told = |text: &str| assert!(text.replace(' ', "").contains(&format!("{share}%")), "{text}");
        told(&all[2].about);
        told(&a.language_told());
        assert!(a.language_told().starts_with("Deutsch"));
        a.language_gaps_show()?;
        let gaps = a.languages_entries(Scope::LanguageGaps);
        assert!(gaps.len() >= 2, "{}", gaps.len());
        Ok(())
    })?;
    at(dir.path(), |a| {
        assert_eq!(a.prefs.set.language, "Deutsch");
        assert_eq!(lang::now().unwrap().code, "de");
        Ok(())
    })
}
/// A text that had no room says all that it is where the pointer rests on it.
#[test]
fn a_word_that_was_cut_is_told_as_a_whole() -> Result<()> {
    use crate::paint::fitting;
    lang::holding(Some(lang::made::long()), || -> Result<()> {
        let mut a = Studio::from_session(super::super::demo()?, "Demo".into());
        a.desk.help.live = true;
        a.windows_start(vec![]);
        let id = a.window_ids()[0];
        let (mut controls, mut others) = (0, 0);
        use crate::bridge::{Action, Tab};
        for tab in [Tab::Mixer, Tab::Devices, Tab::Notes, Tab::Tools(1), Tab::Tools(2), Tab::Tools(4)] {
            a.action(Action::Tab(tab))?;
            texts(&mut a);
            let cuts = fitting::cuts();
            for c in &cuts {
                assert!(!c.whole.ends_with('…'), "{}", c.whole);
                a.window_motion(id, 1., 1.);
                texts(&mut a);
                a.window_motion(id, (c.at.left + c.at.right) / 2., (c.at.top + c.at.bottom) / 2.);
                let before = texts(&mut a);
                a.hint_wait_over();
                a.hint_tick();
                let after = texts(&mut a);
                let hint = a.desk.help.hint.bare.is_some();
                match (hint, a.desk.help.hint.shown.is_some()) {
                    (true, _) => others += 1,
                    (_, true) => controls += 1,
                    _ => continue,
                }
                // It may stand in more than one line.
                let bare = |t: &[String]| t.concat().replace([' ', '\n'], "");
                let count = |t: &[String]| bare(t).matches(&c.whole.replace([' ', '\n'], "")).count();
                assert!(count(&after) > count(&before), "{} is not told: {:?}", c.whole, after.last());
            }
        }
        assert!(controls > 0 && others > 0, "{controls} controls and {others} others");
        Ok(())
    })?;
    // English texts are drawn as they come, and none is cut.
    lang::holding(None, || {
        let mut a = Studio::from_session(super::super::demo()?, "Demo".into());
        texts(&mut a);
        assert!(fitting::cuts().is_empty());
        Ok(())
    })
}
/// Changed while it runs, it looks as if it had been so from the start.
#[test]
fn another_language_is_on_show_at_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut fresh = vec![];
    for name in EACH {
        at(dir.path(), |a| {
            choose(a, name)?;
            for page in [Sheet::Settings, Sheet::Sound, Sheet::Engine] {
                a.open_sheet(page)?;
                a.status.clear();
                fresh.push(texts(a));
            }
            Ok(())
        })?;
    }
    at(dir.path(), |a| {
        let mut n = 0;
        for name in EACH {
            for page in [Sheet::Settings, Sheet::Sound, Sheet::Engine] {
                // It turns while this page is on show.
                a.open_sheet(page)?;
                see(a);
                choose(a, "Español")?;
                see(a);
                choose(a, name)?;
                a.status.clear();
                assert_eq!(texts(a), fresh[n], "{name:?} {page:?}");
                n += 1;
            }
        }
        Ok(())
    })
}
/// Whatever was put together for a page in the old language is made again.
#[test]
fn every_page_turns_into_a_new_language() -> Result<()> {
    let mut old = std::collections::BTreeSet::new();
    let mut pages = 0;
    lang::speaking(None, || {
        crate::studio::commands::tests::every_page(&mut |a| {
            see(a);
            for tongue in [Some(lang::made::marked()), None] {
                lang::speak(tongue);
                a.language_turned();
                a.status.clear();
                if tongue.is_some() {
                    see(a);
                    let left = super::super::windows::tests::small::left_over(a);
                    // What a port sent was written down when it came.
                    let left = left.into_iter().filter(|t| !t.contains(", channel "));
                    old.extend(left.map(|t| format!("{:?}: {t}", a.sheet())));
                }
            }
            pages += 1;
        })
    })?;
    let all: Vec<_> = old.into_iter().collect();
    assert!(pages > 30 && all.is_empty(), "{} are old\n{}", all.len(), all.join("\n"));
    Ok(())
}
#[test]
fn a_language_of_somebody_is_read_from_its_folder() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let own = dir.path().join("languages/Platt");
    std::fs::create_dir_all(&own)?;
    let name = "session.track";
    let entry = lang::file::Texts::all().all.iter().find(|e| e.text == "Settings" && !e.name.contains('@'));
    let entry = entry.map_or(name, |e| e.name);
    let words = |more: &str| format!("language: Platt\ncode: nds\ndecimal: ,\n# {entry}\n< Settings\n> Instellen\n{more}");
    std::fs::write(own.join(FILE), words(""))?;
    at(dir.path(), |a| {
        choose(a, "Platt")?;
        assert_eq!((say("Settings"), say("Track")), ("Instellen", "Track"), "{} {:?}", a.status, lang::now().map(|t| &t.report));
        assert_eq!(a.language_told(), "Platt, 0%");
        // A line that is wrong is named, and the rest is used.
        std::fs::write(own.join(FILE), words("# no.such\n> x\n"))?;
        choose(a, "Platt")?;
        assert_eq!(say("Settings"), "Instellen");
        let gaps = a.languages_entries(Scope::LanguageGaps);
        assert!(gaps.iter().any(|g| g.name.contains("no.such")), "{}", gaps.len());
        // One that is no language leaves English, and says so.
        std::fs::write(own.join(FILE), "nothing of the kind")?;
        choose(a, "Platt")?;
        assert!(lang::now().is_none() && a.status.contains("Platt"), "{}", a.status);
        std::fs::write(own.join(FILE), [0xff, 0xfe, 0, 1, 2])?;
        choose(a, "Platt")?;
        assert!(lang::now().is_none());
        std::fs::write(own.join(FILE), vec![b';'; file::MOST_BYTES as usize + 1])?;
        choose(a, "Platt")?;
        assert!(lang::now().is_none() && a.status.contains("too large"), "{}", a.status);
        Ok(())
    })
}

#[test]
fn a_project_is_the_same_file_in_every_language() -> Result<()> {
    let _dir = audio::plugins::tests::setup();
    let mut all = crate::audio::stage_tests::files()?;
    for (n, name) in ["one", "two", "three"].into_iter().enumerate() {
        all.push((name, saved(&crate::audio::graph_tests::union::whole(n)?)?));
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    for (name, bytes) in all {
        std::fs::write(&path, &bytes)?;
        for b in BUILT {
            let tongue = known(b.file).unwrap();
            let again = lang::holding(Some(tongue), || saved(&Session::open(&path)?))?;
            ensure!(again == bytes, "{name} is another file in {}", b.name);
        }
    }
    Ok(())
}
/// The sounds that come with the program, as presets that are written, read and
/// written again.
#[test]
fn a_preset_is_the_same_file_in_every_language() -> Result<()> {
    use crate::session::{library::factory::Thing, preset::{About, Preset}};
    let _dir = audio::plugins::tests::setup();
    let bytes = |p: &Preset| -> Result<Vec<u8>> {
        let mut out = vec![];
        p.write_to(&mut out)?;
        Ok(out)
    };
    for thing in Thing::all() {
        let made = || bytes(&Preset::new(About::named("A sound"), &thing.content()?)?);
        let english = lang::holding(None, made)?;
        for b in BUILT {
            lang::holding(Some(known(b.file).unwrap()), || -> Result<()> {
                ensure!(made()? == english, "{} is made in another way in {}", thing.id(), b.name);
                let read = Preset::read_from(&mut &english[..])?;
                let (content, lost) = read.content()?;
                ensure!(lost.is_empty(), "{} lost {lost:?} in {}", thing.id(), b.name);
                ensure!(bytes(&read)? == english, "{} is written in another way in {}", thing.id(), b.name);
                ensure!(bytes(&Preset::new(About::named("A sound"), &content)?)? == english, "{} is another sound in {}", thing.id(), b.name);
                Ok(())
            })?;
        }
    }
    Ok(())
}
/// What the program itself writes into a project does not go by the language,
/// apart from the names of new things.
#[test]
fn edits_write_the_same_in_every_language() -> Result<()> {
    let made = |tongue| {
        lang::holding(tongue, || -> Result<Vec<u8>> {
            let mut a = Studio::from_session(super::super::demo()?, "Demo".into());
            for id in ["track.mute", "clip.duplicate", "track.level-up", "devices.add"] {
                if let Some(i) = commands::registry().find(id) {
                    if a.blocked_in(i, &a.layers_below()).is_none() {
                        a.perform(i)?;
                    }
                }
            }
            let owner = Owner::Track(0);
            for p in auto::list(&a.now.session, owner).into_iter().take(12) {
                a.arrange_change("Curve", |s| auto::store(s, owner, &p, vec![auto::Point::new(0, 0.5, auto::Shape::Linear)]))?;
            }
            saved(&a.now.session)
        })
    };
    let english = made(None)?;
    for b in BUILT {
        ensure!(made(Some(known(b.file).unwrap()))? == english, "another project in {}", b.name);
    }
    Ok(())
}

/// The name in the language finds a thing, and so does the English one.
#[test]
fn things_are_found_by_both_names() -> Result<()> {
    let dir = tempfile::tempdir()?;
    at(dir.path(), |a| {
        for name in ["Deutsch", "Español"] {
            choose(a, name)?;
            let i = commands::index("go.settings");
            let here = commands::registry().list[i].name.text().to_string();
            for query in ["Settings", &here] {
                a.palette_open(Scope::All);
                a.type_text(query)?;
                let p = a.desk.palette.take().unwrap();
                let at = p.rows.iter().position(|e| e.pick == Pick::Command(i));
                assert!(at.is_some_and(|n| n < 3), "{name}: {query} is at {at:?}");
            }
            // The manual as well: by the title of the language and the English.
            let own = a.desk.help.texts.title("page.mixer");
            for query in [&*own, "mixer"] {
                shell_tests::keys(a, "Shift+F8")?;
                a.type_text(query)?;
                let m = a.desk.help.manual.take().context("no manual")?;
                assert_eq!(m.reader.place.topic, "page.mixer", "{name}: {query}");
            }
        }
        Ok(())
    })
}
#[test]
fn a_comma_is_typed_where_the_language_has_one() -> Result<()> {
    let dir = tempfile::tempdir()?;
    at(dir.path(), |a| {
        for (name, text) in [("Deutsch", "124,5"), ("Español", "98,25"), ("", "77.5")] {
            choose(a, name)?;
            a.tempo_typed(0, text)?;
            let want: f64 = text.replace(',', ".").parse()?;
            let map = a.now.session.sections();
            assert!((session::tempo::at(&map, 0).bpm.f64() - want).abs() < 1e-3, "{text}");
        }
        // Fields of the inspector and points of automation take it as well, and
        // both take a point in every language.
        let volume = auto::info(&a.now.session, Owner::Track(0), &auto::Param::Volume).context("no volume")?;
        for name in ["Deutsch", "Español"] {
            choose(a, name)?;
            for text in ["-3,5 dB", "-3.5 dB"] {
                ensure!(super::super::inspector::number(text)?.0 == -3.5, "{text}");
                let v = super::super::strands::parsed(&volume.scale, text).context("means nothing")?;
                ensure!(volume.scale.show(v) == "-3,5 dB", "{text} is {}", volume.scale.show(v));
            }
        }
        Ok(())
    })
}

/// The sound does not wait for a language, and nothing that plays asks for one.
#[test]
fn a_song_plays_on_while_the_language_changes() -> Result<()> {
    let play = |turn: bool| -> Result<Vec<f32>> {
        lang::speaking(None, || {
            let song = track("Tone", 96_000, |n| ((n % 97) as f32 / 97. - 0.5) * 0.5);
            let double = audio::io::double::Double::new(2, 2);
            double.bench().tape = Some(vec![]);
            let mut d = desk(double, vec![song])?;
            d.action(Action::Play)?;
            for n in 0..40 {
                if turn && n > 5 {
                    let name = EACH[n % EACH.len()];
                    d.prefs.set.language = name.into();
                    d.language_settle();
                    see(&mut d);
                }
                d.run(1_024)?;
                ensure!(d.play.is_some(), "it stopped: {}", d.status);
            }
            Ok(d.tape(0))
        })
    };
    let (still, turned) = (play(false)?, play(true)?);
    ensure!(still.iter().any(|x| *x != 0.), "nothing was heard");
    ensure!(still == turned, "it sounds different");
    Ok(())
}
#[test]
fn nothing_on_the_network_reads_or_changes_the_language() {
    let all = commands::registry().list.iter();
    let ours: Vec<_> = all.filter(|c| c.id.starts_with("help.language")).collect();
    assert_eq!(ours.len(), 3);
    for c in ours {
        assert!(!crate::studio::control::net::host::allowed(&c.id), "{}", c.id);
    }
}
/// Everything that a file of the help says is read, and is about something.
#[test]
fn the_help_of_every_language_is_read_without_a_fault() {
    let english = help::article::english();
    for b in BUILT {
        let book = Book::read(b.help.iter().copied());
        assert!(book.bad.is_empty(), "{}: {:?}", b.name, book.bad.first());
        for t in book.topics() {
            assert!(english.topic(&t.id).is_some(), "{}: {}", b.name, t.id);
        }
        let c = Cover::of(Some(known(b.file).unwrap()), Some(&book));
        println!("{}: {}", b.name, c.text());
        assert!(c.topics > 30, "{}: {}", b.name, c.topics);
        // What the first tour tells, and the pages that somebody meets first.
        for id in english.topics().filter(|t| t.id.starts_with("tour.")).map(|t| t.id.as_str()) {
            assert!(book.topic(id).is_some(), "{}: {id}", b.name);
        }
    }
    let areas: std::collections::BTreeSet<_> = english.topics().map(|t| t.area.as_str()).collect();
    // What the help itself says around its topics is no topic.
    for a in areas.into_iter().filter(|a| *a != "Words of the help") {
        assert!(help::article::AREAS.contains(&a), "{a} is in no language");
    }
}
