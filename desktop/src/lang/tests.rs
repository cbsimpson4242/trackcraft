// SPDX-License-Identifier: GPL-3.0-or-later
//! What a language file may say, what is done with one that is broken, and what
//! the two that come with the program say about numbers.
use super::{
    file::{Report, Texts, MOST_BYTES},
    rules::{numbered, parts, same_places, Part, Rule},
    *,
};
use std::{borrow::Cow, sync::OnceLock};

const FILES: [(&str, &str); 2] = [
    ("de", include_str!("../../../skia-studio/src/help/de/interface.lang")),
    ("es", include_str!("../../../skia-studio/src/help/es/interface.lang")),
];
fn german() -> &'static Tongue {
    static ONE: OnceLock<&'static Tongue> = OnceLock::new();
    ONE.get_or_init(|| Tongue::read(FILES[0].1).unwrap())
}
fn spanish() -> &'static Tongue {
    static ONE: OnceLock<&'static Tongue> = OnceLock::new();
    ONE.get_or_init(|| Tongue::read(FILES[1].1).unwrap())
}
/// What a small file is read as.
fn read(text: &str) -> &'static Tongue {
    Tongue::read(&format!("language: Test\ncode: x-test\n{text}")).unwrap()
}
fn whys(r: &Report) -> Vec<(usize, &str)> {
    r.lines.iter().map(|l| (l.line, l.why)).collect()
}

#[test]
fn both_languages_are_whole_and_say_how_whole_they_are() {
    for (code, tongue) in [("de", german()), ("es", spanish())] {
        let r = &tongue.report;
        assert_eq!(tongue.code, code);
        assert_eq!(tongue.decimal, ',', "{code}");
        assert!(r.lines.is_empty() && r.more == 0, "{code}: {:?}", r.lines);
        assert_eq!((r.unused, r.changed), (0, 0), "{code}");
        // What waits for its words is English, and is counted.
        assert_eq!(r.have + r.waiting + r.missing, r.all, "{code}");
        assert!(r.all > 15_000 && r.percent() >= 95, "{code}: {} of {}", r.have, r.all);
    }
}
#[test]
fn every_place_of_every_text_is_in_both_languages() {
    // Reading looks at the places too. This asks what comes out of it.
    for tongue in [german(), spanish(), made::long(), made::backwards()] {
        for e in &Texts::all().all {
            let all = parts(e.text);
            if e.one.is_none() && all.iter().any(|p| matches!(p, Part::Place(_))) {
                let own = tongue.template(e.text);
                if let (None, false) = (own, e.name.contains('@')) {
                    assert!(tongue.report.waiting > 0, "{}: {}", tongue.code, e.name);
                }
                if let Some(own) = own {
                    assert!(same_places(own, &all), "{}: {}", tongue.code, e.name);
                }
            }
        }
    }
}
#[test]
fn each_number_has_its_form_in_both_languages() {
    let numbers = [0, 1, 2, 5, 21, 1_000_000];
    let all = |tongue| numbers.map(|n| holding(tongue, || count(n, "track")));
    let track = |n: usize| format!("{n} {}", if n == 1 { "track" } else { "tracks" });
    assert_eq!(all(None), numbers.map(track));
    let spur = |n: usize| format!("{n} {}", if n == 1 { "Spur" } else { "Spuren" });
    assert_eq!(all(Some(german())), numbers.map(spur));
    let pista = |n: usize| match n {
        1 => "1 pista".to_string(),
        // Whole millions take one more word.
        1_000_000 => format!("{n} de pistas"),
        _ => format!("{n} pistas"),
    };
    assert_eq!(all(Some(spanish())), numbers.map(pista));

    // Every text with two forms has both everywhere, and the number is in it
    // wherever the English has it.
    for tongue in [german(), spanish()] {
        for e in &Texts::all().all {
            let Some(one) = e.one else { continue };
            for n in numbers {
                let english = parts(if n == 1 { one } else { e.text });
                let find = |place: &str| Some(if place == "n" { "\u{1}" } else { "x" });
                let Some(own) = tongue.several(n, one, e.text, &find) else {
                    assert!(tongue.report.waiting > 0, "{}: {}", tongue.code, e.name);
                    continue;
                };
                let has = english.contains(&Part::Place("n".into()));
                assert!(n == 1 || own.contains('\u{1}') == has, "{} {n}: {}", tongue.code, e.name);
            }
        }
    }
}
#[test]
fn a_language_with_more_forms_uses_them() {
    // Rules as a Slavic language has them.
    let t = read(
        "plural one: n % 10 = 1 and n % 100 != 11\n\
         plural few: n % 10 = 2..4 and n % 100 != 12..14\n\
         plural many:\n\
         # session.catalog.inside.tracks\n<one {n} track\n<other {n} tracks\n\
         >one {n} a\n>few {n} b\n>many {n} c\n",
    );
    let name = Texts::all().all.iter().find(|e| e.text == "{n} tracks" && e.one == Some("{n} track"));
    assert_eq!(name.unwrap().name, "session.catalog.inside.tracks");
    assert_eq!(whys(&t.report), []);
    let all = [0, 1, 2, 5, 11, 12, 21, 22, 1_000_000].map(|n| holding(Some(t), || count(n, "track")));
    assert_eq!(all, ["0 c", "1 a", "2 b", "5 c", "11 c", "12 c", "21 a", "22 b", "1000000 c"]);
    let r = |t: &str| Rule::read(t);
    assert!(r("n = 0..1").unwrap().holds(0) && !r("n = 0..1").unwrap().holds(2));
    for bad in ["n", "x = 1", "n % 0 = 1", "n = a", "n = 5..1 or"] {
        assert!(r(bad).is_none_or(|r| !r.holds(3)), "{bad}");
    }
}

#[test]
fn places_go_where_the_language_wants_them() {
    let all = Texts::all();
    let e = all.all.iter().find(|e| e.one.is_none() && e.text.starts_with("{") && {
        let p = parts(e.text);
        p.len() == 3 && matches!((&p[0], &p[2]), (Part::Place(_), Part::Place(_)))
    });
    let e = e.unwrap();
    let p = parts(e.text);
    let (Part::Place(a), Part::Place(b)) = (&p[0], &p[2]) else { unreachable!() };
    let t = read(&format!("# {}\n< {}\n> {{{b}}} <- {{{a}}} <- {{{b}}}\n", e.name, e.text));
    assert_eq!(t.report.have, 1, "{:?}", t.report.lines);
    let own = t.template(e.text).unwrap();
    let find = |n: &str| Some(if n == a { "A" } else { "B" });
    assert_eq!(rules::fill(own, &find), "B <- A <- B");

    // A name that somebody gave is put in as it is, whatever it looks like.
    let (name, number) = ("{0} 1.5 {name}", 2.5f32);
    let text = holding(Some(german()), || told!("{name}   •   {number}", name = name.to_string(), number));
    assert_eq!(text, "{0} 1.5 {name}   •   2,5");
    let odd = "a\u{1}b\u{2}c\u{3}".to_string();
    let text = holding(Some(german()), || told!("{name}   •   {number}", name = odd, number));
    assert!(text.contains("abc"), "{text:?}");
}
#[test]
fn a_program_text_is_told_from_a_name() {
    let own = String::from("Mixer volume Copy Paste");
    holding(Some(german()), || {
        assert_eq!(say("Track"), "Spur");
        assert_eq!("Track".show(), "Spur");
        // Somebody called a track so.
        assert_eq!(String::from("Track").show(), "Track");
        assert_eq!(own.show(), own);
        assert_eq!(super::own("Track").show(), "Track");
        assert_eq!(known("Track").show(), "Spur");
        // Twice through the language is as good as once.
        assert_eq!(say(say("Track")), "Spur");
        let status: Said = said!("Track");
        assert!(status.is("Track") && status.text() == "Spur");
        let e = (|| -> anyhow::Result<()> { bail!("Select a track first") })();
        assert_ne!(e.unwrap_err().to_string(), "Select a track first");
        assert_eq!(plainly(|| say("Track")), "Track");
        assert_eq!(counted!(3, "{n} track", "{n} tracks"), "3 Spuren");
    });
    assert_eq!(say("Track"), "Track");
}

#[test]
fn a_comma_is_typed_and_a_point_is_kept() {
    let of = |tongue, text: &'static str| holding(tongue, || typed(text).into_owned());
    for t in [german(), spanish()] {
        assert_eq!(of(Some(t), "1,5"), "1.5");
        assert_eq!(of(Some(t), "-3,25 dB"), "-3.25 dB");
        assert_eq!(of(Some(t), "120.5"), "120.5");
        assert_eq!(of(Some(t), ",5"), ".5");
        // A list of names or numbers stays one.
        assert_eq!(of(Some(t), "1, 2, 3"), "1, 2, 3");
        assert_eq!(of(Some(t), "drums, bass"), "drums, bass");
        assert_eq!(holding(Some(t), || decimal("0.75 s".into())), "0,75 s");
        assert_eq!(holding(Some(t), || told!("{seconds:.2} s", seconds = 1.5f64)), "1,50 s");
    }
    assert_eq!(of(None, "1,5"), "1,5");
    assert_eq!(decimal("0.75 s".into()), "0.75 s");
}

#[test]
fn a_broken_file_leaves_english_and_says_where() {
    assert!(Tongue::read("").is_err());
    assert!(Tongue::read("# lang.track\n> x").is_err());
    let track = Texts::all().all.iter().find(|e| e.text == "Track" && !e.name.contains('@')).unwrap().name;
    let moved = Texts::all().all.iter().find(|e| {
        e.one.is_none() && e.text.contains("{name}") && parts(e.text).len() == 2
    });
    let moved = moved.unwrap();
    let head = "language: Test\ncode: x-test\nnonsense\nplural odd: n is odd\n";
    let long = "x".repeat(4_001);
    let far = "y".repeat(500);
    let file = [
        head.to_string(),
        format!("# {track}\n< Track\n> \u{7}bell\n"),
        "# no.such.text\n< Gone\n> Weg\n".into(),
        format!("# {}\n< {}\n> without its place\n", moved.name, moved.text),
        format!("# {}\n> {{name}} {{other}}\n", moved.name),
        format!("# {track}\n> {long}\n"),
        format!("# {track}\n> {far}\n"),
        format!("# {track}\n> \u{202e}kcart\n"),
        format!("# {track}\n> two\\nlines\n"),
        format!("# {track}\n>\n"),
        format!("# {track}\n>one Spur\n>other Spuren\n"),
        format!("# {track}\nneither\n"),
    ]
    .concat();
    let t = Tongue::read(&file).unwrap();
    assert_eq!(t.report.have, 0, "{:?}", t.report.lines);
    assert_eq!(holding(Some(t), || say("Track")), "Track");
    let all: Vec<_> = t.report.lines.iter().map(|l| l.why).collect();
    for why in [
        "no text has begun yet",
        "this is no rule for a plural",
        "it has characters that are no text",
        "the program has no such text",
        "its places in braces are not those of the English",
        "the text is too long",
        "it is far too long",
        "it begins a new line where the English has only one",
        "this text is there twice",
        "it begins with no mark",
        "it needs one text and no forms",
    ] {
        assert!(all.contains(&why), "{why} is not among {all:?}");
    }
    // Each of them says where it is, in the language of the program.
    let first = &t.report.lines[0];
    assert!(first.text().starts_with(&format!("Line {}", first.line)), "{}", first.text());

    // Words for another English text are used, and that is told.
    let t = read(&format!("# {track}\n< Trak\n> Spur\n"));
    assert_eq!(holding(Some(t), || say("Track")), "Spur");
    assert_eq!((t.report.changed, t.report.lines.len()), (1, 1));
}
#[test]
fn a_huge_or_hostile_file_does_no_harm() {
    let big = format!("language: Big\ncode: x\n;{}", "x".repeat(MOST_BYTES as usize));
    assert_eq!(Tongue::read(&big).err(), Some("the file is too large"));
    // As many entries as fit, and none of them is one of the program.
    let many: String = (0..120_000).map(|n| format!("# a.{n}\n> b\n")).collect();
    let t = read(&many);
    assert_eq!((t.report.have, t.report.unused), (0, 60_000));
    assert!(t.report.lines.len() <= 500 && t.report.more > 50_000);
    // Bytes of any kind, thrown by dice that always fall the same.
    let mut dice = 7u32;
    let mut turn = move |n: usize| {
        dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (dice >> 8) as usize % n
    };
    let signs = ["#", " ", "\n", "<", ">", "{", "}", "one", "other", "?", ";", ":", "plural ", "\\", "\u{0}", "n %", "= 1", "é", "{name}"];
    let names: Vec<_> = Texts::all().all.iter().map(|e| e.name).collect();
    for _ in 0..300 {
        let mut file = String::new();
        for _ in 0..200 {
            file += match turn(6) {
                0 => names[turn(names.len())],
                _ => signs[turn(signs.len())],
            };
        }
        let t = read(&file);
        holding(Some(t), || {
            let _ = (say("Track"), count(3, "track"), told!("{name}   •   {number}", name = own("x"), number = 1.5));
        });
    }
    // A file cannot name another folder by its code.
    let t = Tongue::read("language: X\ncode: ../../etc\n").unwrap();
    assert_eq!(t.code, "und");
}

#[test]
fn a_name_is_found_in_both_languages() {
    holding(Some(german()), || {
        assert_eq!(english("Spur").as_deref(), Some("Track"));
        assert_eq!(meant(" Kein ", &["none"]).or(meant("none", &["none"])), Some("none"));
        // Sorted as the language does, and not by the numbers of the letters.
        let mut all = vec!["Zug", "Übergang", "Ufer", "Äther", "Anfang"];
        all.sort_by_key(|t| order(t));
        assert_eq!(all, ["Anfang", "Äther", "Übergang", "Ufer", "Zug"]);
    });
    holding(Some(spanish()), || {
        let mut all = vec!["ola", "ñandú", "nube", "ácido", "azul"];
        all.sort_by_key(|t| order(t));
        assert_eq!(all, ["ácido", "azul", "nube", "ñandú", "ola"]);
    });
    assert_eq!(english("Track"), None);
}
#[test]
fn a_text_that_is_put_together_can_be_shorter_as_well() {
    let missing = Texts::all().all.iter().find(|e| e.text == "{name} (missing)").unwrap().name;
    let add = Texts::all().all.iter().find(|e| e.text == "Add" && !e.name.contains('@')).unwrap().name;
    let file = |less: &str| format!("language: X\ncode: x\n# {add}\n> Hinzufügen\n~ Neu\n# {missing}\n> {{name}} (fehlt)\n{less}");
    let less = |file: &str, name: &'static str| {
        holding(Some(read(file)), || shorter(&told!("{name} (missing)", name)).map(Cow::into_owned))
    };
    // In its own wording, with a shorter word in its place, or with both.
    assert_eq!(less(&file("~ {name}?"), "Out 42").as_deref(), Some("Out 42?"));
    assert_eq!(less(&file(""), "Add").as_deref(), Some("Neu (fehlt)"));
    assert_eq!(less(&file("~ {name}?"), "Add").as_deref(), Some("Neu?"));
    assert_eq!(less(&file(""), "Out 42"), None);
    // One that loses what stands in its place is none.
    assert_eq!(less(&file("~ fehlt"), "Out 42"), None);
    assert_eq!(read(&file("~ fehlt")).report.lines.len(), 1);
}
#[test]
fn a_number_of_things_can_be_shorter_as_well() {
    let bar = Texts::all().all.iter().find(|e| e.text == "{n} bars" && e.one.is_some()).unwrap().name;
    let head = "language: X\ncode: x\nplural one: n = 1\nplural other:\n";
    let file = |less: &str| format!("{head}# {bar}\n>one {{n}} compás\n>other {{n}} compases\n~ {less}\n");
    holding(Some(read(&file("{n} c."))), || {
        for (n, whole, less) in [(1, "1 compás", "1 c."), (16, "16 compases", "16 c.")] {
            assert_eq!(count(n, "bar"), whole);
            assert_eq!(shorter(whole).as_deref(), Some(less));
        }
    });
    for wrong in ["c.", "{n} compases y más"] {
        assert_eq!(whys(&read(&file(wrong)).report).len(), 1, "{wrong}");
    }
}
#[test]
fn a_shorter_wording_is_there_for_where_a_word_has_no_room() {
    let name = |text: &str| Texts::all().all.iter().find(|e| e.text == text && !e.name.contains('@')).unwrap().name;
    let (add, stop) = (name("Add"), name("Settings"));
    let file = |short: &str| format!("language: X\ncode: x\n# {add}\n> Hinzufügen\n~ {short}\n# {stop}\n> Einstellungen\n");
    let t = read(&file("Neu"));
    holding(Some(t), || {
        let less = |word| shorter(word).map(Cow::into_owned);
        assert_eq!((less("Hinzufügen"), less("Einstellungen"), less("Neu")), (Some("Neu".into()), None, None));
        assert_eq!(say("Add"), "Hinzufügen");
    });
    assert!(t.report.lines.is_empty());
    for wrong in ["Hinzufügen", "", "Noch viel länger", "{n}", "a\\nb"] {
        let t = read(&file(wrong));
        assert!(t.shorter("Hinzufügen").is_none(), "{wrong}");
    }
    assert_eq!(whys(&read(&file("Noch viel länger")).report), [(5, "its shorter wording is not shorter")]);
    assert_eq!(shorter("Hinzufügen"), None);
}
#[test]
fn names_that_differ_by_numbers_share_an_entry() {
    assert_eq!(numbered("3 Point 1.5"), ("{n} Point {m}".into(), vec!["3".into(), "1.5".into()]));
    holding(Some(german()), || {
        assert_eq!(say("Point 7"), "Punkt 7");
        assert_eq!(say("12 Point 3"), "12 Punkt 3");
    });
}
#[test]
fn a_text_that_tells_of_fields_keeps_them_as_they_are() {
    const FIELDS: &str = "Fields: {project} {marker} {number} {date} {take} {depth} {rate}, \
        and for stems also {track} {stem}";
    assert!(german().known(FIELDS).is_some(), "the files page says something else now");
    let word = holding(Some(german()), || say(FIELDS));
    assert!(word.starts_with("Felder: {project} {marker}"), "{word}");
    // Once is enough for the text of it.
    assert!(std::ptr::eq(word, holding(Some(german()), || say(FIELDS))));
}
/// Values and names that somebody gave come through here all day long. They take
/// no room away from the words of the program.
#[test]
fn whatever_is_looked_up_leaves_room_for_the_names_of_the_program() {
    let t = Tongue::read(FILES[0].1).unwrap();
    holding(Some(t), || {
        assert_eq!(&*known("Point 7").words(), "Punkt 7");
        assert_eq!(&*known("7.5 of mine").words(), "7,5 of mine");
    });
    assert_eq!(t.kept(), 0);
}
#[test]
fn a_percent_sign_stands_where_the_language_has_it() {
    let level = |n: usize| told!("{n}%", n);
    let x = || (level(80), told!("{x:+.1}%", x = 2.5), decimal("-3.5%".into()), told!("{name}: {n}", name = own("50%"), n = 2));
    let all = |a: &str, b: &str, c: &str| (a.into(), b.into(), c.into(), "50%: 2".into());
    assert_eq!(holding(None, x), all("80%", "+2.5%", "-3.5%"));
    for t in [german(), spanish()] {
        assert_eq!(holding(Some(t), x), all("80 %", "+2,5 %", "-3,5 %"));
    }
}
/// An optimized build keeps equal constants once. Then a button would say the
/// other meaning of its word, and another one after the next change.
#[test]
fn a_word_with_two_meanings_is_never_taken_for_the_other() {
    for ((place, word), plain) in twice::ALL.iter().zip(twice::PLAIN) {
        assert_eq!(word, plain);
        assert_ne!(word.as_ptr(), plain.as_ptr(), "{word} of {place}");
    }
    let both = || (say("Wrap").to_string(), say(twice::MATHS_WRAP).to_string());
    assert_eq!(holding(Some(german()), both), ("Einpacken".into(), "Umbruch".into()));
}
#[test]
fn made_up_languages_change_every_text() {
    for t in [made::long(), made::backwards()] {
        assert!(t.report.lines.is_empty(), "{:?}", t.report.lines.first());
        assert_eq!(t.report.have, t.report.all);
    }
    let (mut before, mut after) = (0, 0);
    for e in Texts::all().all.iter().filter(|e| e.one.is_none() && !e.text.contains('{')) {
        before += e.text.chars().count();
        let own = holding(Some(made::long()), || say(e.text));
        after += own.chars().count();
    }
    let more = after as f64 / before as f64;
    assert!((1.3..1.5).contains(&more), "{more}");
    assert!(made::backwards().backwards && !made::long().backwards);
}
