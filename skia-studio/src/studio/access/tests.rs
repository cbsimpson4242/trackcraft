// SPDX-License-Identifier: GPL-3.0-or-later
//! The program as somebody has it who cannot see it. Every test here goes
//! through a message bus of its own, see `reader.rs`: what is said while keys
//! are pressed, and what a reader can do by itself.
use super::{
    super::{
        nest::edits::{New, Where},
        shell_tests::{self, keys, look, steps, SIZES},
    },
    reader::*,
    wire::{Arg, Kind},
    *,
};
use crate::audio::{instruments::Kind as Instrument, pace::Watch};

#[path = "front_tests.rs"]
mod front;
#[path = "hands_tests.rs"]
mod hands;
#[path = "steps_tests.rs"]
mod steps;
#[path = "walks_tests.rs"]
mod walks;

/// The project as it would be saved, whether it was edited yet or not.
fn saved(a: &Studio) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("song.tcs");
    a.now.session.phrased().unwrap().save(&p, false).unwrap();
    std::fs::read(p).unwrap()
}
/// The song that a new window opens with, without the tour.
fn song() -> Studio {
    let mut a = Studio::new(None).unwrap();
    a.desk.help.tour = None;
    a
}
fn stage() -> Stage {
    Stage::new(song())
}
/// With the keys in the arrangement.
fn arranger() -> Stage {
    let mut s = stage();
    s.press("`");
    s
}
/// Without what comes by itself, which depends on the time.
fn plain(all: Vec<String>) -> Vec<String> {
    all.into_iter().filter(|t| !t.starts_with("~ ")).collect()
}
impl Stage {
    /// Run a command, as the palette does.
    fn run(&mut self, id: &str) -> Vec<String> {
        self.r.events.clear();
        if let Err(e) = self.a.perform(commands::index(id)) {
            self.a.status = format!("{e:#}");
            self.a.access_fail(&format!("{e:#}"));
        }
        self.settle();
        plain(self.heard())
    }
    fn press(&mut self, k: &str) -> Vec<String> {
        self.key(k);
        plain(self.heard())
    }
    fn types(&mut self, text: &str) -> Vec<String> {
        self.type_in(text);
        plain(self.heard())
    }
    /// What the reader brings about, and what is heard of it.
    fn does(&mut self, t: &Thing, what: &str) -> Vec<String> {
        self.r.events.clear();
        self.act(t, what);
        self.settle();
        plain(self.heard())
    }
    /// Wait until this is announced.
    fn hears(&mut self, text: &str) {
        self.until(text, |s| {
            s.r.events.iter().any(|m| {
                let said = match m.arg(3) {
                    Some(Arg::Any(a)) => a.text(),
                    a => a.and_then(Arg::text),
                };
                m.member == "Announcement" && said.is_some_and(|t| t.contains(text))
            })
        });
    }
}

// ---------------------------------------------------------------- the tree

#[test]
fn the_tree_can_be_walked_and_everything_in_it_has_a_name() {
    let mut s = stage();
    let pages = [
        "go.devices",
        "go.mixer",
        "go.sound",
        "go.settings",
        "help.palette",
    ];
    for page in pages {
        s.run(page);
        let walked = s.walk();
        let mut copied = s.all();
        assert_eq!(walked.len(), copied.len(), "{page}");
        for t in &walked {
            let i = copied.iter().position(|c| c.path == t.path).unwrap();
            let mut c = copied.swap_remove(i);
            if t.path == ROOT {
                // The desktop, which is not ours.
                c.parent.clear();
            }
            assert_eq!(&c, t, "asked for alone and with all others");
            assert!(!t.name.is_empty(), "{page}: {t:?}");
            assert!(t.is("enabled") || t.role == "list item", "{page}: {t:?}");
        }
        let window = walked.iter().find(|t| t.role == "frame").unwrap();
        assert!(window.is("active") && window.name.contains("After Hours"));
        assert_eq!(
            walked.iter().filter(|t| t.is("focused")).count(),
            1,
            "{page}"
        );
    }
}

#[test]
fn each_kind_of_control_has_its_role_value_and_states() {
    let mut s = stage();
    s.run("go.settings");
    // One of a few choices, which can be off and is no switch for that.
    let t = s.find("spin button", "Autosave");
    assert!(!s.value(&t).is_empty() && !t.about.is_empty(), "{t:?}");
    let t = s.find("toggle button", "Samples in tempo");
    let on = s.a.prefs.set.browser.fit;
    assert!(t.is("checkable") && t.is("pressed") == on && t.is("checked") == on);
    s.act(&t, "activate");
    assert_eq!(s.thing(&t.path).is("pressed"), !on);
    assert_eq!(s.a.prefs.set.browser.fit, !on);
    let t = s.find("push button", "Snapshots");
    assert!(!t.is("checkable") && !t.about.is_empty());
    // A knob has a range and a step, and its value as a number and as text.
    s.run("go.devices");
    let t = s.find("slider", "Cutoff");
    let [low, high, step, now] = s.number(&t);
    assert!(
        low < now && now < high && step > 0.,
        "{low} {step} {high} {now}"
    );
    let text = s.value(&t);
    assert!(text.ends_with("hertz"), "{text}");
    let t = s.find("page tab", "Devices");
    assert!(t.is("selected"));
    let other = s.find("page tab", "Mixer");
    assert!(!other.is("selected") && other.is("selectable"));
    let bar = s.find("status bar", "Status");
    assert!(bar.children > 0);
}

#[test]
fn every_control_there_is_has_a_role_a_name_and_a_description() {
    // Those that are in the list, as they would be on their page.
    let mut kinds = [0; 4];
    for c in controls::all().filter(|c| c.named()) {
        let turns = c.turns();
        for (value, smooth) in [("", false), ("On", false), ("Saw", false), ("5 dB", true)] {
            let role = names::sort(value, turns, smooth);
            let k = match role {
                tree::Role::Button => 0,
                tree::Role::Toggle => 1,
                tree::Role::Spin => 2,
                tree::Role::Slider => 3,
                other => panic!("{} is a {other:?}", c.id()),
            };
            kinds[k] += 1;
        }
        assert!(!say::line(c.label).is_empty(), "{}", c.id());
        let told = help::pages::of_control(&c).is_some() || !c.about().is_empty();
        assert!(told || c.alias().is_some(), "{} has no description", c.id());
    }
    assert!(kinds.iter().all(|k| *k > 100), "{kinds:?}");
}

/// Looks at pages without a bus, for everything that lacks something.
#[derive(Default)]
struct Look {
    met: std::collections::HashSet<controls::Sheet>,
    seen: usize,
    bad: std::collections::BTreeSet<String>,
}
impl Look {
    fn at(&mut self, a: &mut Studio, page: &str) {
        shell_tests::see(a);
        let (tree, ways) = a.access_tree(true);
        self.met.extend(a.sheet());
        for (i, t) in a.panel.tools.iter().enumerate() {
            let told = a.tool_card(i).is_some_and(|c| !c.name.trim().is_empty());
            if !told {
                self.bad
                    .insert(format!("{page}: {} {:?} is not told", t.group, t.label));
            }
        }
        for n in &tree.nodes {
            if n.name.trim().is_empty() {
                self.bad
                    .insert(format!("{page}: {:?} without a name", n.role));
            }
            use tree::Role::{Button, Slider, Spin, Toggle};
            if !matches!(n.role, Button | Toggle | Slider | Spin) {
                continue;
            }
            self.seen += 1;
            // A name is no sentence.
            if n.name.trim_end_matches('.').contains(". ") {
                self.bad.insert(format!("{page}: {} is long", n.name));
            }
            let named = n.name.chars().any(char::is_alphanumeric);
            if !named {
                self.bad.insert(format!("{page}: {} is no name", n.name));
            }
            if n.about.is_empty() {
                self.bad
                    .insert(format!("{page}: {} has no description", n.name));
            }
            if !ways.contains_key(&n.id) || n.acts.is_empty() {
                self.bad
                    .insert(format!("{page}: nothing can be done with {}", n.name));
            }
            if matches!(n.role, Slider | Spin) && n.value.is_empty() {
                self.bad.insert(format!("{page}: {} has no value", n.name));
            }
        }
        assert!(tree.focus().is_some(), "{page} has no focus");
    }
    fn end(self) {
        println!("{} controls looked at", self.seen);

        let all: Vec<_> = self.bad.into_iter().collect();
        assert!(all.is_empty(), "{} bad\n{}", all.len(), all.join("\n"));
    }
}

#[test]
fn every_page_tells_all_of_its_controls() {
    let mut a = song();
    let mut l = Look::default();
    let tabs = [Tab::Devices, Tab::Mixer, Tab::Notes];
    let pages = (0..PAGES.len()).map(Tab::Tools);
    for tab in tabs.into_iter().chain(pages) {
        a.action(Tab(tab)).unwrap();
        l.at(&mut a, &format!("{tab:?}"));
    }
    // And each set of controls, on a track that plays an instrument.
    a.layout_show(layout::Kind::Mix).unwrap();
    l.at(&mut a, "the whole mixer");
    a.stem_mark(Some(session::stemtypes::Type::Drums)).unwrap();
    a.stems_show(true).unwrap();
    l.at(&mut a, "the stems view");
    a.stems_show(false).unwrap();
    a.layout_show(layout::Kind::Arrange).unwrap();
    a.slot_with_takes().unwrap();
    a.slot_lanes_toggle().unwrap();
    l.at(&mut a, "the takes of a slot");
    a.slot_lanes_toggle().unwrap();
    a.slots_with_automation().unwrap();
    l.at(&mut a, "automation in slots");
    a.sweep_open().unwrap();
    l.at(&mut a, "the curves of an automation clip");
    a.action(Select(0)).unwrap();
    let mut sheets: Vec<_> = controls::all().map(|c| c.sheet).collect();
    sheets.dedup();
    plays(&mut a, Instrument::ALL[0]);
    for sheet in &sheets {
        // From where all of them can be opened.
        a.action(Select(0)).unwrap();
        a.action(Tab(Tab::Devices)).unwrap();
        match a.open_sheet(*sheet) {
            Ok(()) => l.at(&mut a, &format!("{sheet:?}")),
            Err(e) => println!("{sheet:?}: {e:#}"),
        }
    }
    // These have no such list, and are told from what they draw, and the
    // container is in the next test.
    use controls::Sheet::{Audio, Automation, Container};
    let own = |s: &&controls::Sheet| matches!(s, Audio | Automation | Container);
    let missed = sheets.iter().find(|s| !l.met.contains(s) && !own(s));
    assert!(missed.is_none(), "{missed:?}");
    l.end();
}
fn plays(a: &mut Studio, kind: Instrument) {
    let new = New::Instrument(Some(kind));
    a.nest_add(new, Where::Instead).unwrap();
}
#[test]
fn every_page_of_every_instrument_is_told() {
    let mut l = Look::default();
    let mut a = song();
    for kind in Instrument::ALL {
        plays(&mut a, kind);
        a.open_instrument().unwrap();
        shell_tests::see(&mut a);
        // The first control goes through them.
        let mut first = None;
        while let Some(t) = a.panel.tools.first() {
            let now = t.value.clone();
            if first.as_ref() == Some(&now) {
                break;
            }
            l.at(&mut a, &format!("{}, {now}", kind.name()));
            first.get_or_insert(now);
            a.adjust(0, 1).unwrap();
            shell_tests::see(&mut a);
        }
    }
    l.end();
}
/// The bars of slices on the picture are told by the controls beside it, and a
/// picture in a topic of the help by its title.
#[test]
fn slices_and_pictures_of_the_help_are_told() {
    let mut a = song();
    plays(&mut a, Instrument::Sampler);
    a.help_open(help::Place::topic("modulator.Stack"));
    shell_tests::see(&mut a);
    let (tree, _) = a.access_tree(true);
    let line = "Even: Equal steps from -1 for the first voice";
    let found = |n: &tree::Node| n.name.starts_with(line);
    let some: Vec<_> = tree.nodes.iter().map(|n| &n.name).collect();
    assert!(tree.nodes.iter().any(found), "{some:?}");
}
#[test]
fn every_device_and_container_is_told() {
    let mut l = Look::default();
    let mut a = song();
    a.nest_list(Where::Behind).unwrap();
    let all = a.nest_entries(None);
    a.desk.palette = None;
    assert!(all.len() > 100);
    for (i, e) in all.iter().enumerate() {
        // Plug-ins are files, and a chain needs its container.
        if matches!(e.category.as_ref(), "Plug-in" | "Chain" | "Instrument") {
            continue;
        }
        a.nest.wants = Where::Behind;
        let depth = a.undo.len();
        if a.nest_run(i).is_err() {
            continue;
        }
        a.desk.palette = None;
        a.action(Tab(Tab::Devices)).unwrap();
        l.at(&mut a, &e.name);
        if a.nest_open().is_ok() {
            l.at(&mut a, &format!("{}, its page", e.name));
        }
        while a.undo.len() > depth {
            a.action(Undo).unwrap();
        }
    }
    l.end();
}

// ------------------------------------------------------ the focus and values

#[test]
fn the_focus_and_the_values_are_heard_while_keys_are_pressed() {
    let mut s = stage();
    let said = s.run("go.mixer");
    assert_eq!(said, ["Mixer: Prism Arp: Volume, slider, -4.7 decibels"]);
    assert_eq!(
        s.focused().about,
        "Its level in the mix. At 0 decibels it plays as it is"
    );
    // Readers remember where a thing was, so in another place it is another.
    let strip = s.focused().path;
    s.run("go.devices");
    let all = s.all();
    assert!(all.iter().all(|t| t.path != strip));
    assert!(all.iter().any(|t| t.name == "Volume" && t.role == "slider"));
    s.run("go.mixer");
    assert_eq!(s.focused().path, strip);
    assert_eq!(s.press("Up"), ["-3.7 decibels"]);
    assert_eq!(s.press("Down"), ["-4.7 decibels"]);
    assert_eq!(s.press("Tab"), ["Pan, slider, 9 left"]);
    assert_eq!(s.press("Right"), ["Deep Kick: Pan, slider, center"]);
    // Something else than what has the focus is turned with a key.
    s.key("M");
    s.hears("Mute on, Deep Kick");
    assert_eq!(
        s.press("Ctrl+End"),
        ["Master: Volume, slider, -4.9 decibels"]
    );
    assert_eq!(s.press("Tab"), ["Crossfader, slider, Middle"]);
    assert_eq!(
        s.press("Tab"),
        ["Crossfader curve, spin button, Constant power"]
    );
    s.run("go.settings");
    assert_eq!(s.press("Tab"), ["Look: Theme, spin button, Dark"]);
    assert_eq!(s.press("Tab"), ["Contrast, spin button, Normal"]);
    // Enter asks, and the control has the focus again with what was taken.
    let said = s.press("Enter");
    assert!(said[0].starts_with("Choices for Contrast"), "{said:?}");
    let said = s.press("Down");
    assert!(said[0].starts_with("Stronger, 3 of"), "{said:?}");
    let said = s.press("Enter");
    assert_eq!(said, ["Settings page: Look: Contrast, spin button, Stronger"]);
    assert_eq!(s.press("Shift+Enter"), ["Normal"]);
    // A knob with a unit.
    s.run("go.time");
    let mut heard = vec![];
    for _ in 0..6 {
        heard.extend(s.press("Tab"));
    }
    assert!(
        heard
            .iter()
            .all(|t| t.contains("button") || t.contains("slider")),
        "{heard:?}"
    );
}

#[test]
fn a_reader_turns_a_knob_as_a_key_does() {
    let mut s = stage();
    s.run("go.devices");
    let t = s.find("slider", "Cutoff");
    let before = s.number(&t)[3];
    let song = saved(&s.a);
    s.set(&t, 1200.).unwrap();
    s.settle();
    assert!(s.value(&t).starts_with("1.2"), "{}", s.value(&t));
    assert!((s.number(&t)[3] - 1200.).abs() < 1.);
    assert_eq!(steps(&s.a), 1);
    // Twice is two steps, as nobody holds a button in between.
    s.act(&t, "increment");
    let up = s.number(&t)[3];
    assert!(up > 1200.);
    s.act(&t, "decrement");
    assert!((s.number(&t)[3] - 1200.).abs() < 1.);
    assert_eq!(steps(&s.a), 3);
    for _ in 0..3 {
        s.press("Ctrl+Z");
    }
    assert_eq!(s.number(&t)[3], before);
    assert!(saved(&s.a) == song);
    // More than there is is the end of the range, and no number is refused.
    let [_, high, ..] = s.number(&t);
    s.set(&t, 1e9).unwrap();
    s.settle();
    assert_eq!(s.number(&t)[3], high);
    assert!(s.set(&t, f64::NAN).is_err());
}

#[test]
fn a_step_on_the_mixer_is_the_same_by_key_and_by_reader() {
    let (mut one, mut two) = (stage(), stage());
    one.run("go.mixer");
    two.run("go.mixer");
    one.press("Up");
    let t = two.focused();
    assert_eq!(t.name, "Volume");
    two.act(&t, "increment");
    assert!(saved(&one.a) == saved(&two.a));
    one.press("Ctrl+End");
    one.press("Down");
    let master = two
        .all()
        .into_iter()
        .rfind(|t| t.role == "slider" && t.name == "Volume");
    let master = master.unwrap();
    two.act(&master, "decrement");
    assert_eq!(one.a.now.session.master, two.a.now.session.master);
    assert_eq!(steps(&one.a), steps(&two.a));
    // The one in the bar at the top is the same.
    let bar = two.find("slider", "Master volume");
    two.set(&bar, 0.).unwrap();
    two.settle();
    assert!((two.a.now.session.master - 1.).abs() < 1e-4);
    assert_eq!(steps(&two.a), 3);
}

// ----------------------------------------------------------------- refusals

#[test]
fn what_a_key_may_not_do_is_refused_for_a_reader_too() {
    let mut s = stage();
    s.run("go.devices");
    let t = s.find("slider", "Cutoff");
    let before = saved(&s.a);
    s.a.live.running = true;
    let why = s.set(&t, 500.).unwrap_err();
    assert!(why.contains("Stop the performance"), "{why}");
    s.hears("Stop the performance");
    s.a.live.running = false;
    assert!(saved(&s.a) == before);
    // A question lies over the page. It is answered first.
    s.run("track.mute");
    let before = saved(&s.a);
    s.run("project.close");
    let why = s.set(&t, 500.).unwrap_err();
    assert!(why.contains("Close what lies over"), "{why}");
    assert!(saved(&s.a) == before);
    let b = s.find("push button", "Cancel");
    s.act(&b, "activate");
    s.set(&t, 500.).unwrap();
    // A control that is gone since says so.
    let t = s.find("tree item", "Filter");
    s.run("go.settings");
    let m = s.call(&t.path, "org.a11y.atspi.Action", "DoAction", vec![0.into()]);
    assert_ne!(m.kind, Kind::Reply, "it is on another page");
}

#[test]
fn the_inspector_tells_and_takes_what_its_keys_do() {
    let (mut one, mut two) = (stage(), stage());
    one.run("view.inspect");
    two.run("view.inspect");
    let rows = one.a.inspector.rows.len();
    let mut names = vec![];
    for _ in 0..rows {
        let t = one.focused();
        let at = &one.a.inspector.rows[one.a.inspector.at];
        assert!(t.name.starts_with(&*at.label), "{t:?}");
        assert!(
            !t.about.is_empty() && !t.about.starts_with("The panel"),
            "{t:?}"
        );
        names.push(t.name);
        one.press("Down");
    }
    assert!(names.iter().any(|n| n == "Volume") && names.iter().any(|n| n == "Mute"));
    // Raised by a key and by the reader, it is the same step.
    for name in ["Volume", "Pan", "Mute"] {
        let at = |s: &Stage| {
            s.a.inspector
                .rows
                .iter()
                .rposition(|r| r.label == name)
                .unwrap()
        };
        for s in [&mut one, &mut two] {
            while s.a.inspector.at != at(s) {
                let down = s.a.inspector.at < at(s);
                s.press(if down { "Down" } else { "Up" });
            }
        }
        let before = steps(&one.a);
        one.press("Enter");
        let t = two.focused();
        let what = if name == "Mute" {
            "activate"
        } else {
            "increment"
        };
        two.does(&t, what);
        assert!(saved(&one.a) == saved(&two.a), "{name}");
        assert_eq!(
            (steps(&one.a), steps(&two.a)),
            (before + 1, before + 1),
            "{name}"
        );
    }
}

// ------------------------------------------------------------------- lists

#[test]
fn the_palette_is_searched_read_and_used() {
    let mut s = stage();
    let said = s.run("help.palette");
    assert!(
        said[0].starts_with("Find dialog: ") && said[0].contains("entry"),
        "{said:?}"
    );
    s.type_in("mixer lay");
    s.hears("result");
    assert_eq!(plain(s.heard()), ["insert: mixer lay"]);
    s.run("help.palette");
    s.run("help.palette");
    s.types("theme");
    let said = s.press("Down");
    assert!(said[0].contains(", 2 of "), "{said:?}");
    let list = s.find("list", "Found");
    assert_eq!(
        list.children,
        s.a.desk.palette.as_ref().unwrap().rows.len() as i64
    );
    let row = s.focused();
    assert!(row.is("selected") && row.role == "list item" && row.index == 1);
    // Back to the text: the row that is left is not read again.
    let said = s.press("Backspace");
    assert_eq!(said[0], "delete: e");
    assert!(
        said[1].contains("entry, them") && said.len() == 2,
        "{said:?}"
    );
    // Using a row closes it and does what the row says.
    s.types("e");
    let row = s.find("list item", "Next theme");
    let theme = s.a.prefs.set.theme;
    s.does(&row, "activate");
    assert!(s.a.desk.palette.is_none());
    assert!(s.a.prefs.set.theme != theme);
}

/// The list of a choice is a dialog with a list in it. It says what is chosen
/// and what cannot be taken, and the control has the focus again afterwards.
#[test]
fn the_list_of_a_choice_is_told_and_used() {
    use crate::{audio::routing::Output, studio::mixer::Lane};
    let mut s = stage();
    let add = |s: &mut Stage, name: &str| s.a.now.session.routing.add(name).unwrap();
    let (room, echo) = (add(&mut s, "Small room"), add(&mut s, "Long echo"));
    let at = s.a.now.session.routing.index(echo).unwrap();
    s.a.now.session.routing.buses[at].output = Output::Bus(room);
    s.a.rebuild().unwrap();
    s.a.undo.clear();
    s.run("go.mixer");
    let strip = |s: &Stage| {
        let strips = &s.a.mixer.strips;
        strips.iter().position(|t| t.lane == Lane::Bus(room)).unwrap()
    };
    let at = strip(&s);
    s.a.mixer_select(at).unwrap();
    s.press("Tab");
    while s.a.mixer.spot != crate::studio::mixer::Spot::Output {
        s.press("Tab");
    }
    let control = s.focused();
    let said = s.press("Enter");
    assert!(said[0].starts_with("Choices for "), "{said:?}");
    let list = s.find("list", "Choices for");
    let rows = s.a.desk.choices.as_ref().unwrap().rows.len();
    assert_eq!(list.children, rows as i64);
    let row = s.focused();
    assert!(row.role == "list item" && row.is("selected"), "{row:?}");
    assert!(row.name.contains("Master") && row.name.contains("chosen now"), "{}", row.name);
    let no = s.find("list item", "Long echo");
    assert!(!no.is("enabled") && no.name.contains("feed back"), "{no:?}");
    s.does(&no, "activate");
    assert!(s.a.desk.choices.is_some());
    assert_eq!(steps(&s.a), 0);
    s.types("sends");
    let yes = s.find("list item", "Sends only");
    s.does(&yes, "activate");
    assert!(s.a.desk.choices.is_none());
    let at = s.a.now.session.routing.index(room).unwrap();
    assert_eq!(s.a.now.session.routing.buses[at].output, Output::Off);
    assert_eq!(steps(&s.a), 1);
    assert_eq!(s.focused().name, control.name);
}

#[test]
fn a_long_list_tells_its_length_and_the_rows_around_the_chosen_one() {
    let mut s = stage();
    s.run("help.shortcuts");
    let count = s.a.desk.editor.as_ref().unwrap().rows.len();
    let list = s.find("list", "Actions");
    assert_eq!(list.children, count as i64);
    assert!(list.is("manages-descendants") && count > 1000);
    let said = s.press("End");
    assert!(
        said[0].ends_with(&format!("{count} of {count}")),
        "{said:?}"
    );
    s.press("Tab");
    let said = s.press("Shift+Tab");
    assert!(said[0].contains(&format!("{count} of {count}")), "{said:?}");
    let first = s.press("Home");
    assert!(first[0].ends_with(&format!("1 of {count}")), "{first:?}");
}

#[test]
fn the_questions_about_a_shortcut_are_told() {
    let mut s = stage();
    s.run("help.shortcuts");
    s.types("Duplicate track");
    let said = s.press("Enter").join(" ");
    assert!(
        said.contains("Press the new keys for Duplicate track"),
        "{said}"
    );
    let said = s.press("F10").join(" ");
    for part in ["F10 already runs ", "Swap keys"] {
        assert!(said.contains(part), "{said}");
    }
    let asks = s
        .all()
        .into_iter()
        .find(|t| t.name.starts_with("F10 already runs "));
    assert!(asks.unwrap().about.contains("gives Alt+D to the other"));
}

#[test]
fn the_browser_tells_its_results_and_uses_one() {
    let mut s = stage();
    let said = s.run("file.library");
    assert_eq!(said, ["Browser: Search the browser, entry"]);
    assert_eq!(s.types("reverb"), ["insert: reverb"]);
    // The sounds of the library are read and searched beside the program.
    browser::tests::settle(&mut s.a).unwrap();
    s.settle();
    let said = s.press("Down");
    let count = s.a.browser.count();
    assert!(said[0].ends_with(&format!(", 2 of {count}")), "{said:?}");
    // The first one chooses, the second uses it, like two clicks.
    let list = s.find("list", "Results");
    let row = s
        .all()
        .into_iter()
        .find(|t| t.parent == list.path && t.index == 0)
        .unwrap();
    s.act(&row, "activate");
    assert_eq!((s.a.browser.at, steps(&s.a)), (0, 0));
    s.act(&row, "activate");
    s.settle();
    assert_eq!(steps(&s.a), 1, "{}", s.a.status);
}

#[test]
fn a_question_is_read_and_answered() {
    let mut s = stage();
    s.run("track.mute");
    let said = s.run("project.close");
    assert_eq!(said, ["Close After Hours? dialog: Save, push button"]);
    let d = s.find("dialog", "Close");
    assert!(d.is("modal") && !d.about.is_empty());
    assert_eq!(s.press("Tab"), ["Discard changes, push button"]);
    let b = s.find("push button", "Cancel");
    s.act(&b, "activate");
    assert!(s.a.desk.ask.is_none());
}

#[test]
fn a_field_is_typed_into_by_keys_and_by_a_reader() {
    let mut s = arranger();
    s.run("view.inspect");
    let row = s.find("push button", "Name, Prism Arp");
    let said = s.does(&row, "activate");
    assert!(said.last().unwrap().contains("dialog: ") && said.last().unwrap().contains("entry"));
    let field = s.focused();
    assert_eq!((field.role.as_str(), field.is("editable")), ("entry", true));
    let old = s.text(&field);
    let args = vec!["Lead ü".into()];
    let m = s.call(
        &field.path,
        "org.a11y.atspi.EditableText",
        "SetTextContents",
        args,
    );
    assert_eq!(m.body[0].switch(), Some(true), "{}", m.text(0));
    assert_eq!(s.text(&field), "Lead ü");
    assert_ne!(old, "Lead ü");
    assert_eq!(s.types("!"), ["insert: !"]);
    let ok = s.find("push button", "Accept");
    s.act(&ok, "activate");
    assert_eq!(steps(&s.a), 1);
    let named = |s: &Stage| {
        let l = &s.a.now.session.tracks[0].lane;
        l.name == "Lead ü!" || l.clips.iter().any(|c| c.cue().name == "Lead ü!")
    };
    assert!(named(&s));
    s.press("Ctrl+Z");
    assert!(!named(&s));
}

// ------------------------------------------------- pages that draw their own

#[test]
fn the_arrangement_tells_tracks_clips_and_folders() {
    let mut s = stage();
    let said = s.press("`");
    assert_eq!(said, ["Clip Prism Arp 1, bar 1 to bar 2, 1 of 7"]);
    assert_eq!(s.press("Tab"), ["Clip Prism Arp 2, bar 2 to bar 3, 2 of 7"]);
    assert_eq!(s.press("Down"), ["Deep Kick, 7 clips, 2 of 6"]);
    let list = s.find("list", "Tracks");
    assert_eq!(list.children, 6);
    // The reader chooses another track, and then a clip of it.
    let t = s.find("list item", "Sub Bass");
    assert_eq!(s.does(&t, "activate"), ["Sub Bass, 6 clips, 3 of 6"]);
    assert_eq!(s.a.now.track, 2);
    let c = s.find("list item", "Clip Sub Bass 2");
    let said = s.does(&c, "activate");
    assert!(
        said[0].starts_with("Clip Sub Bass 2, bar 4 to bar 5"),
        "{said:?}"
    );
    let i = s.find("toggle button", "Mute");
    s.does(&i, "activate");
    s.run("track.group");
    let f = s.focused();
    assert!(f.name.contains("folder") && f.is("expanded"), "{f:?}");
    let said = s.does(&f, "activate");
    assert_eq!(said, ["not expanded"]);
    assert!(s.thing(&f.path).is("collapsed"));
}

/// On a track with both kinds of clips each says which it is, and on any other
/// nobody has to hear it.
#[test]
fn clips_of_a_mixed_track_say_what_they_hold() {
    let mut a = song();
    a.now.session.tracks = vec![session::create("Voice".into(), |w| {
        (0..96_000).try_for_each(|_| Ok(w.write_sample(0.1)?))
    })
    .unwrap()];
    (a.now.track, a.now.clip) = (0, 0);
    a.tidy();
    assert!(!a.clip_name(0, 0).contains("audio"), "{}", a.clip_name(0, 0));
    a.cursor = 192_000;
    a.clip_draw(&[0], 192_000, 288_000).unwrap();
    let t = &a.now.session.tracks[0];
    assert!(t.lane.mixed());
    for (j, c) in t.lane.clips.iter().enumerate() {
        let word = if t.keys(c) { ", notes, " } else { ", audio, " };
        assert!(a.clip_name(0, j).contains(word), "{}", a.clip_name(0, j));
    }
}
#[test]
fn the_piano_roll_tells_the_note_and_the_cursor() {
    let mut s = stage();
    s.run("go.midi");
    let t = s.find("push button", "New sequence");
    s.act(&t, "activate");
    let said = s.run("go.notes");
    let f = s.focused();
    assert!(f.name.contains("Note cursor, "), "{said:?} {f:?}");
    let said = s.press("Enter");
    assert!(
        said[0].contains("velocity") && said[0].contains("1 of 1"),
        "{said:?}"
    );
    let said = s.press("Right");
    assert!(said[0].starts_with("Note cursor, "), "{said:?}");
    s.press("Left");
    let n = s.focused();
    assert_eq!(n.name, "C 4, bar 1, 0.25 beats, velocity 96");
    // The reader goes to it from somewhere else.
    s.press("Right");
    assert_eq!(
        s.does(&n, "activate"),
        ["C 4, bar 1, 0.25 beats, velocity 96, 1 of 1"]
    );
    s.press("Delete");
    assert!(s
        .focused()
        .name
        .starts_with("Note cursor, C 4, bar 1, no note"));
}

#[test]
fn the_patch_canvas_tells_modules_and_knobs() {
    let mut s = stage();
    let said = s.run("go.patch");
    assert_eq!(said, ["Patch page: Patch canvas, no modules yet"]);
    let said = s.press("A");
    assert!(said[0].contains("Add a module dialog: "), "{said:?}");
    s.types("filter");
    let said = s.press("Down");
    assert!(said[0].contains(", 2 of "), "{said:?}");
    let said = s.press("Enter");
    assert_eq!(said, ["Multi filter, 1 of 1"]);
    assert_eq!(s.find("list", "Modules").children, 1);
    // Its sockets and knobs, one after the other.
    let mut heard = vec![];
    let mut knob = None;
    for _ in 0..12 {
        heard.extend(s.press("Tab"));
        let f = s.focused();
        if f.role == "slider" && knob.is_none() {
            knob = Some(f);
            break;
        }
    }
    assert!(
        heard[0].ends_with("input Audio, free, push button"),
        "{heard:?}"
    );
    let knob = knob.unwrap();
    let before = s.number(&knob)[3];
    let n = steps(&s.a);
    let said = s.press("Alt+Up");
    assert_eq!(said, [s.value(&knob)]);
    let up = s.number(&knob)[3];
    assert!(up > before);
    s.act(&knob, "decrement");
    assert!((s.number(&knob)[3] - before).abs() < 1e-3 * before.abs().max(1.));
    s.set(&knob, up).unwrap();
    s.settle();
    assert!((s.number(&knob)[3] - up).abs() < 1e-3 * up.abs().max(1.));
    assert_eq!(steps(&s.a), n + 3);
}

/// Texts and frames of the canvas are a list beside the modules, each in full.
#[test]
fn the_patch_canvas_tells_what_is_written_on_it() {
    let mut s = stage();
    s.run("go.patch");
    s.press("A");
    s.types("saw");
    s.press("Enter");
    s.run("patch.frame");
    s.run("patch.name");
    s.types("Source");
    s.press("Enter");
    s.run("patch.text");
    s.types("Open the filter slowly, and only in the second half of the song");
    s.press("Enter");
    let all = s.find("list", "Texts and frames");
    assert_eq!(all.children, 2);
    let said = s.run("patch.next-mark");
    assert_eq!(said, ["Frame: Source, 1 module, Saw, 2 of 2"]);
    let said = s.run("patch.next-mark");
    let text = "Text: Open the filter slowly, and only in the second half of the song";
    assert_eq!(said, [format!("{text}, 1 of 2")]);
    // A reader goes there by itself, and opens it.
    let frame = s.find("list item", "Frame: Source");
    s.does(&frame, "activate");
    let c = &s.a.patch;
    assert!(c.mark == Some(patch::Mark::Frame(0)) && c.popup.is_some());
    s.press("Esc");
    // Back at a module the list of modules has the focus.
    let said = s.press("Right");
    assert!(said[0].starts_with("Saw, "), "{said:?}");
}

#[test]
fn the_list_of_devices_tells_what_is_chosen() {
    let mut s = stage();
    s.run("go.devices");
    s.r.events.clear();
    s.a.tree_enter().unwrap();
    s.settle();
    assert_eq!(plain(s.heard()), ["Synth, Instrument, 1 of 4"]);
    assert_eq!(s.press("Down"), ["Filter, 2 of 4"]);
    assert_eq!(s.focused().role, "tree item");
    let row = s.find("tree item", "Delay");
    assert_eq!(s.does(&row, "activate"), ["Delay, 4 of 4"]);
}

// ----------------------------------------------------------- announcements

#[test]
fn errors_interrupt_and_playing_is_said_but_not_too_often() {
    let mut s = stage();
    s.run("go.patch");
    s.key("Delete");
    let said = s.heard();
    assert!(said.iter().any(|t| t.starts_with("! ")), "{said:?}");
    // A key that is held does not repeat it. Time goes on as this test says,
    // however long the machine takes: half a second for the key, and then six
    // tenths for the line that counts.
    let mut now = Instant::now();
    s.a.access.clock = Some(now);
    s.key("Delete");
    s.heard();
    for _ in 0..5 {
        now += Duration::from_millis(100);
        s.a.access.clock = Some(now);
        s.key("Delete");
        let said = s.heard();
        assert!(!said.iter().any(|t| t.starts_with("! ")), "{said:?}");
    }
    // Pressed again later it is.
    now += Duration::from_secs(1);
    s.a.access.clock = Some(now);
    s.key("Delete");
    assert!(s.heard().iter().any(|t| t.starts_with("! ")));
    // A line that counts is told now and then.
    s.r.events.clear();
    for i in 0..60 {
        now += Duration::from_millis(10);
        s.a.access.clock = Some(now);
        s.a.status = format!("Export {i}%");
        s.step();
    }
    s.settle();
    let count = s.heard().iter().filter(|t| t.contains("Export")).count();
    assert!((1..=4).contains(&count), "told {count} times");
    s.a.access.clock = Some(now + Duration::from_secs(1));
    s.a.status = "Saved the song".into();
    s.step();
    s.hears("Saved the song");
}

// ------------------------------------------- no bus, nobody there, and off

#[test]
fn without_a_bus_or_a_reader_nothing_is_made_and_nothing_waits() {
    let work = |a: &mut Studio| {
        for k in ["`", "Tab", "Down", "Ctrl+K", "Esc"] {
            keys(a, k).unwrap();
            a.access_tick();
            look(a, SIZES[0]);
            a.access_show(true, true);
        }
    };
    // Nothing there, a place where nobody answers, and no address at all.
    let dir = tempfile::tempdir().unwrap();
    let nobody = format!("unix:path={}", dir.path().join("bus").display());
    for address in [None, Some(nobody), Some("rubbish".into())] {
        let mut a = song();
        let begin = Watch::start();
        a.access_start(address.clone(), Arc::new(|| ()));
        assert!(begin.elapsed() < Duration::from_millis(500));
        work(&mut a);
        assert!(a.access.tree.is_none() && a.access.made.is_none());
        assert_ne!(a.access_line(), "Yes");
    }
    // A bus, and nobody who looks.
    let mut s = Stage::quiet(song(), false);
    work(&mut s.a);
    assert!(s.a.access.made.is_none());
    s.until("the bus is found", |s| s.a.access_line() == "No reader");
    s.a.access_help().unwrap();
    assert!(s.a.status.contains("No screen reader"), "{}", s.a.status);
}

#[test]
fn the_setting_decides_who_is_answered() {
    let mut s = stage();
    assert_eq!(s.a.access_line(), "Yes");
    s.run("go.settings");
    let t = s.find("spin button", "Support");
    assert_eq!(s.value(&t), "Automatic");
    s.a.prefer(|p| p.reader = settings::Reader::Off);
    s.step();
    assert_eq!(
        (s.a.access_line(), s.a.access.tree.is_none()),
        ("Off", true)
    );
    // On also answers without anybody saying that they are there.
    let mut s = Stage::quiet(song(), false);
    s.a.prefer(|p| p.reader = settings::Reader::On);
    s.until("it joins", |s| s.a.access_line() == "Nobody yet");
}

#[test]
fn a_reader_that_comes_later_is_found() {
    let mut s = Stage::quiet(song(), false);
    s.until("the bus is found", |s| s.a.access_line() == "No reader");
    s.r.turn(true);
    s.r.listen();
    s.until("the program joins", |s| {
        s.a.access_line() == "Yes" && s.r.said("focused")
    });
    s.r.stop();
}

/// Prints how long a picture takes, with nobody there and with a reader.
#[test]
fn a_picture_takes_no_longer_while_nobody_listens() {
    let round = |a: &mut Studio, k: usize| {
        let begin = Watch::start();
        a.access_tick();
        let _ = keys(
            a,
            if k.is_multiple_of(2) {
                "Tab"
            } else {
                "Shift+Tab"
            },
        );
        a.access_show(true, true);
        begin.elapsed()
    };
    let mut off = song();
    off.action(Tab(Tab::Mixer)).unwrap();
    shell_tests::see(&mut off);
    let mut quiet = Stage::quiet(song(), false);
    quiet.a.action(Tab(Tab::Mixer)).unwrap();
    shell_tests::see(&mut quiet.a);
    let mut all = [vec![], vec![]];
    for k in 0..400 {
        all[0].push(round(&mut off, k));
        all[1].push(round(&mut quiet.a, k));
    }
    let [a, b] = all.map(|mut t| {
        t.sort();
        t[t.len() / 2]
    });
    println!("a key: {a:?} without a bus, {b:?} with a bus and nobody there");
    assert!(b < a + Duration::from_micros(200), "{a:?} {b:?}");
    let mut heard = stage();
    heard.run("go.mixer");
    let mut trees = vec![];
    for _ in 0..40 {
        let begin = Instant::now();
        heard.a.access_tree(true);
        trees.push(begin.elapsed());
    }
    trees.sort();
    println!("a tree with a reader: {:?}", trees[20]);
}

#[test]
fn automation_lanes_and_points_are_told() {
    let mut s = arranger();
    s.run("lanes.open");
    let lane = "Gain, Envelope, automation lane of Prism Arp";
    let said = s.press("Enter");
    assert_eq!(
        said,
        [format!("Devices page: {lane}, 0 points, now 0 decibels")]
    );
    let n = steps(&s.a);
    let said = s.press("Enter");
    assert_eq!(said, [format!("{lane}, point 1 of 1, bar 1, 0 decibels")]);
    assert_eq!(steps(&s.a), n + 1);
    let said = s.press("Up");
    assert_eq!(said, [format!("{lane}, point 1 of 1, bar 1, 0.2 decibels")]);
    let said = s.run("go.automation");
    assert!(
        said[0].starts_with("Auto page: Automation curve Envelope, Gain"),
        "{said:?}"
    );
    assert!(said[0].ends_with("1 point"), "{said:?}");
    assert!(s.press("Right")[0].contains("point 1 of 1"));
    let said = s.press("Tab");
    assert_eq!(
        said,
        ["Automation curve: Owner, spin button, Track 1 Prism Arp"]
    );
}
#[test]
fn automation_in_slots_is_told() {
    let mut a = song();
    a.slots_with_automation().unwrap();
    a.action(Tab(Tab::Tools(9))).unwrap();
    let mut s = Stage::new(a);
    let t = s.find("table cell", "Scene 1, Rise, automation of Volume");
    s.does(&t, "activate");
    assert_eq!(s.a.live.bus.map(|_| s.a.live.slot), Some(0));
}
#[test]
fn takes_of_a_slot_are_told_and_marked() {
    let mut a = song();
    a.slot_with_takes().unwrap();
    let mut s = Stage::new(a);
    let said = s.press("V");
    assert_eq!(said, ["Take 2, heard in part 1 of 1, 2 of 3"]);
    assert_eq!(s.press("Down"), ["Take 3, not used, 3 of 3"]);
    let n = steps(&s.a);
    assert_eq!(s.press("K"), ["Take 3, not used, 1 mark"]);
    let m = s.find("spin button", "Marks of Take 3");
    s.does(&m, "increment");
    s.does(&m, "increment");
    s.does(&m, "decrement");
    assert_eq!(steps(&s.a), n + 4);
    let (i, p) = (s.a.now.track, crate::session::takes::Place::Slot(0));
    let marks = |a: &Studio| a.now.session.takes(i, p).unwrap().takes[2].mark;
    assert_eq!(marks(&s.a), 2);
    // The reader chooses another one.
    let t = s.find("list item", "Take 1");
    s.does(&t, "activate");
    assert_eq!(s.a.live.lanes.take, 0);
}
#[test]
fn audio_events_are_told() {
    use crate::session::{edits::Cut, events::Op, stretch::Progress, takes::Place};
    let mut a = song();
    let cut = Op::Slice(Cut::Grid(1.), None);
    let song = &mut a.now.session;
    song.edit_events(3, Place::Clip(0), &[0], &cut, &Progress::default())
        .unwrap();
    (a.now.track, a.now.clip) = (3, 0);
    a.action(Tab(Tab::Notes)).unwrap();
    let mut s = Stage::new(a);
    let list = s.find("list", "Audio events");
    assert_eq!(list.children, 4);
    let mut heard = vec![];
    for _ in 0..3 {
        heard.extend(s.press("Tab"));
    }
    assert_eq!(
        heard[2],
        "Event 3, 1 second to 1.5 seconds, 0 decibels, 3 of 4"
    );
    let n = steps(&s.a);
    let event = "Event 3, 1 second to 1.5 seconds, plus 1 decibel";
    assert_eq!(s.press("Alt+Up"), [event]);
    assert_eq!(s.press("U"), [format!("{event}, muted")]);
    assert_eq!(steps(&s.a), n + 2);
    // The reader chooses another one.
    let all = s.all();
    let e = all
        .iter()
        .find(|t| t.parent == list.path && t.index == 0)
        .unwrap();
    let said = s.does(e, "activate");
    assert_eq!(
        said,
        ["Event 1, 0 seconds to 0.5 seconds, 0 decibels, 1 of 4"]
    );
    assert_eq!(s.a.events.picks, [0]);
}
#[test]
fn the_window_of_a_drawn_curve_is_a_dialog_with_its_points() {
    let mut a = song();
    a.action(Tab(Tab::Tools(modulation::PAGE))).unwrap();
    a.sway_new(crate::audio::modulation::Kind::Drawn).unwrap();
    a.action(Tab(Tab::Tools(modulation::PAGE))).unwrap();
    let mut s = Stage::new(a);
    let said = s.run("shape.edit");
    let title = "Drawn curve, Curve of the modulator Drawn LFO dialog: ";
    assert_eq!(
        said,
        [format!("{title}Point at 0%, level 0%, line, 1 of 3")]
    );
    assert_eq!(s.press("Tab"), ["Point at 50%, level 100%, line, 2 of 3"]);
    let said = s.press("Down");
    assert!(said[0].starts_with("Point at 50%, level 9"), "{said:?}");
    // The list of pictures and back.
    let said = s.press("P");
    assert!(said[0].contains(", 1 of "), "{said:?}");
    s.press("P");
    let last = s
        .all()
        .into_iter()
        .find(|t| t.name.starts_with("Point at 100%"));
    let said = s.does(&last.unwrap(), "activate");
    assert_eq!(said, ["Point at 100%, level 0%, 3 of 3"]);
    let d = s.find("dialog", "Drawn curve");
    assert!(d.is("modal"));
    let mut buttons = s.all();
    buttons.retain(|t| t.parent == d.path && t.role == "push button");
    let b = buttons
        .iter()
        .find(|t| t.name == "Close curve window")
        .unwrap();
    s.act(b, "activate");
    assert!(!s.a.drawing());
}
#[test]
fn the_window_of_a_wavetable_is_a_dialog_with_its_cycles_and_harmonics() {
    let mut a = song();
    a.action(Tab(Tab::Tools(modulation::PAGE))).unwrap();
    a.sway_new(crate::audio::modulation::Kind::Scan).unwrap();
    a.action(Tab(Tab::Tools(modulation::PAGE))).unwrap();
    let mut s = Stage::new(a);
    let said = s.run("table.edit");
    assert!(said[0].contains("A built-in table plays"), "{said:?}");
    let d = s.find("dialog", "Wavetable");
    assert!(d.is("modal"));
    // A new one is a sine, whose cycle has its place and a button: its crest is a quarter of the way through.
    s.press("W");
    let all = s.all();
    let count = |p: &str| all.iter().filter(|t| t.name.starts_with(p)).count();
    assert_eq!((count("Cycle 1 of 1"), count("At 25%, level 100%")), (2, 1));
    let said = s.press("Right");
    assert!(said[0].starts_with("At 26.6%, level 99.5%, 18 of 64"), "{said:?}");
    let said = s.press("Tab");
    assert!(said[0].starts_with("Harmonic 1, level 100%"), "{said:?}");
    let said = s.press("Right");
    assert!(said[0].starts_with("Harmonic 2, level 0%"), "{said:?}");
    let said = s.press("Up");
    assert!(said[0].starts_with("Harmonic 2, level"), "{said:?}");
    let said = s.press("Tab");
    assert!(said[0].starts_with("Harmonic 2, phase"), "{said:?}");
    // The reader goes to another harmonic and to another table.
    let all = s.all();
    let fifth = all.iter().find(|t| t.name.starts_with("Harmonic 5, level"));
    let said = s.does(fifth.unwrap(), "activate");
    assert!(said[0].starts_with("Harmonic 5, level 0%"), "{said:?}");
    s.press("Tab");
    s.press("Tab");
    let name = crate::audio::wavetable::supply::ALL[1].name;
    let all = s.all();
    let second = all.iter().find(|t| t.name.starts_with(name));
    let said = s.does(second.unwrap(), "activate");
    assert!(said.iter().any(|x| x.contains(name)), "{said:?}");
    let d = s.find("dialog", "Wavetable");
    let mut buttons = s.all();
    buttons.retain(|t| t.parent == d.path && t.role == "push button");
    assert!(buttons.len() > 20, "{}", buttons.len());
    let close = buttons.iter().find(|t| t.name.starts_with("Close"));
    s.act(close.unwrap(), "activate");
    assert!(!s.a.milling());
}
#[test]
fn playing_is_announced() {
    let mut s = stage();
    s.a.live.desk = Some(vec![]);
    s.key("Space");
    assert!(s.a.play.is_some());
    s.hears("Playing");
    s.key("Space");
    s.hears("Stopped");
}
#[test]
fn what_has_the_focus_is_said_aloud_without_a_reader() {
    use std::io::{BufRead, BufReader, Write};
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("speech");
    let door = std::os::unix::net::UnixListener::bind(&at).unwrap();
    let ear = std::thread::spawn(move || {
        let (mut line, _) = door.accept().unwrap();
        let (mut all, mut text) = (vec![], false);
        for l in BufReader::new(line.try_clone().unwrap()).lines() {
            let l = l.unwrap();
            if l == "QUIT" {
                break;
            }
            // The words of a message are answered once, at the dot after them.
            text = l == "SPEAK" || text && l != ".";
            if !text || l == "SPEAK" {
                line.write_all(b"200 OK\r\n").unwrap();
            }
            all.push(l);
        }
        all
    });
    let mut a = song();
    a.action(Tab(Tab::Mixer)).unwrap();
    shell_tests::see(&mut a);
    let speak = commands::index("help.speak");
    assert!(a
        .perform(speak)
        .unwrap_err()
        .to_string()
        .contains("no speech service"));
    a.access.voice = Some(at);
    a.perform(speak).unwrap();
    assert_eq!(a.status, "Said: Volume, -4.7 decibels");
    let heard = ear.join().unwrap();
    let from = heard.iter().position(|l| l == "SPEAK").unwrap();
    assert_eq!(heard[from + 1], "Volume, -4.7 decibels.");
    // What the help says about it, as well.
    assert!(heard[from + 2].len() > 20, "{heard:?}");
}
#[test]
fn a_path_that_is_cut_in_the_picture_is_told_whole() {
    use crate::studio::filing::Sort;
    let dir = tempfile::tempdir().unwrap();
    let long = dir.path().join("A disk with a long name/Recordings of the last summer/Mixes");
    std::fs::create_dir_all(&long).unwrap();
    let path = long.display().to_string();
    let mut a = song();
    a.folder_typed(None, &path).unwrap();
    a.open_mastering().unwrap();
    a.refresh_tools(740.);
    let told = |a: &Studio, label: &str| {
        let i = a.panel.tools.iter().position(|t| t.label == label).unwrap();
        a.tool_card(i).unwrap().name
    };
    assert_eq!(told(&a, "Export folder"), format!("Export folder: {path}"));
    a.folder_choose(Some(Sort::Stems)).unwrap();
    let first = &a.desk.palette.as_ref().unwrap().rows[0];
    assert!(first.about.ends_with("summer/Mixes"), "{}", first.about);
}
