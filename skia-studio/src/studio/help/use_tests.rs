// SPDX-License-Identifier: GPL-3.0-or-later
//! The help as a person uses it: keys and pointer go to what was drawn.
use super::{article::english, *};
use crate::{
    audio::{
        self,
        instruments::{factory, Kind as Plays},
        modular, modulation,
        sound::{Kind as Sounds, Module},
    },
    bridge::Tab as Page,
    studio::{
        commands::{index, registry, Context, Run},
        controls::Sheet,
        keymap::Clash,
        saving::short,
        settings::Hints,
        shell_tests::*,
    },
    theme::Theme,
};
use anyhow::Context as _;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
};

const SMALL: (u32, u32) = SIZES[1];

/// The demo song, made once for each test.
fn song() -> Result<Studio> {
    thread_local!(static DEMO: RefCell<Option<Session>> = const { RefCell::new(None) });
    DEMO.with_borrow_mut(|demo| {
        if demo.is_none() {
            *demo = Some(super::super::demo()?);
        }
        let mut a = Studio::from_session(demo.clone().unwrap(), "Demo".into());
        a.desk.height = 740.;
        a.refresh_tools(740.);
        Ok(a)
    })
}
/// A project with nothing in it, as the program starts for somebody.
fn empty() -> Studio {
    let mut a = Studio::from_session(Session::default(), "Untitled".into());
    a.desk.help.live = true;
    a.desk.height = 740.;
    a.refresh_tools(740.);
    a
}
/// The project as its file would have it.
fn bytes(a: &Studio) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Now.tcs");
    a.now.session.save(&path, false)?;
    Ok(fs::read(path)?)
}
fn topic(a: &Studio) -> &str {
    let p = a.desk.help.panel.as_ref().expect("no help panel");
    &p.reader.place.topic
}
fn row(a: &Studio) -> Option<&str> {
    a.desk.help.panel.as_ref()?.reader.place.row.as_deref()
}
fn book(a: &Studio) -> &Manual {
    a.desk.help.manual.as_ref().expect("the manual is closed")
}
fn point(a: &mut Studio, action: Action) {
    see(a);
    let (x, y) = middle(find(a, action));
    a.motion(x, y);
}
fn plays(a: &mut Studio, kind: Plays) -> Result<()> {
    let mut seq = a.now.session.tracks[0].sequence()?;
    seq.play_with(factory(kind).swap_remove(0));
    a.now.session.reinstrument(0, seq, vec![])?;
    a.open_instrument()?;
    a.refresh_tools(740.);
    Ok(())
}

// --------------------------------------------------------------- the panel

type Way = fn(&mut Studio) -> Result<()>;
#[test]
fn the_panel_tells_about_whatever_has_the_focus() -> Result<()> {
    let ways: &[(&str, Way, &str, Option<&str>)] = &[
        (
            "a page",
            |a| a.action(Tab(Page::Tools(0))),
            "page.session",
            None,
        ),
        (
            "a control",
            |a| {
                a.show_control(Sheet::Session, "Timeline", "Tempo")
                    .map(|_| ())
            },
            "page.session",
            Some("session.timeline.tempo"),
        ),
        (
            "a control that stands for an action",
            |a| {
                a.show_control(Sheet::Session, "Timeline", "Loop")
                    .map(|_| ())
            },
            "page.session",
            Some("session.timeline.loop"),
        ),
        (
            "a setting of a device",
            |a| {
                a.now.session.tracks[0].lane.sound.enabled = true;
                let p = &mut a.now.session.tracks[0].lane.sound;
                p.insert(None, Module::new(Sounds::Compressor))?;
                let mine = |i: &usize| p.module(*i).is_some_and(|m| m.kind == Sounds::Compressor);
                let at = (0..p.len()).find(mine).unwrap();
                a.open_device(at)?;
                a.show_control(Sheet::Sound, device::GROUP, "Threshold")
                    .map(|_| ())
            },
            "device.Compressor",
            Some("/Threshold"),
        ),
        (
            "a setting of an instrument",
            |a| {
                plays(a, Plays::Polysynth)?;
                a.show_control(Sheet::Instrument, "Filter", "Cutoff")
                    .map(|_| ())
            },
            "instrument.Polysynth",
            Some("Filter/Cutoff"),
        ),
        (
            "a module of a patch",
            |a| {
                a.action(Tab(Page::Tools(11)))?;
                a.patch_place(modular::Patch::preset(1))?;
                see(a);
                let p = a.patch_shown().context("no patch")?;
                let some = p.nodes.iter().find(|n| n.kind == modular::Kind::Output);
                a.patch.focus = Some(some.context("no output")?.id);
                a.patch.at = patch::At::Body;
                Ok(())
            },
            "module.Output",
            None,
        ),
        (
            "a modulator",
            |a| {
                a.action(Tab(Page::Devices))?;
                a.sway_add(modulation::Kind::Lfo)?;
                a.show_control(Sheet::Modulators, "Modulator", "Rate")
                    .or_else(|_| a.open_sheet(Sheet::Modulators).map(|_| 0))
                    .map(|_| ())
            },
            "page.modulation",
            None,
        ),
        (
            "the audio page",
            |a| a.perform(index("go.audio-monitors")),
            "page.audio-monitors",
            None,
        ),
        (
            "a control of the audio page",
            |a| {
                a.show_control(Sheet::Wires, "Round trip", "Use as offset")
                    .map(|_| ())
            },
            "page.audio-hardware",
            Some("audio-page.round-trip.use-as-offset"),
        ),
        (
            "a control that every part of the audio page has",
            |a| a.show_control(Sheet::Wires, "Audio", "Page").map(|_| ()),
            "page.audio",
            Some("audio-page.audio.page"),
        ),
        (
            "a setting of a hardware effect",
            |a| {
                let p = &mut a.now.session.tracks[0].lane.sound;
                p.enabled = true;
                p.insert(None, Module::new(Sounds::HardwareFx))?;
                let mine = |i: &usize| p.module(*i).is_some_and(|m| m.kind == Sounds::HardwareFx);
                let at = (0..p.len()).find(mine).unwrap();
                a.open_device(at)?;
                a.show_control(Sheet::Sound, device::GROUP, "Return")
                    .map(|_| ())
            },
            "device.HardwareFx",
            Some("/Return"),
        ),
        (
            "the output of a track in the inspector",
            |a| {
                a.perform(index("view.inspect"))?;
                see(a);
                let rows = &a.inspector.rows;
                let at = rows
                    .iter()
                    .position(|r| r.field == inspector::Field::Output);
                a.inspector.at = at.context("no output")?;
                Ok(())
            },
            "panel.track-ports",
            None,
        ),
        (
            "a note effect",
            |a| {
                a.show_control(Sheet::NoteFx, "Chain", "Add or remove")
                    .map(|_| ())
            },
            "page.notefx",
            Some("notefx.chain.add-or-remove"),
        ),
        (
            "a clip",
            |a| {
                keys(a, "Alt+Home").ok();
                a.arrange.focus = true;
                Ok(())
            },
            "page.clips",
            None,
        ),
        (
            "the piano roll",
            |a| a.action(Tab(Page::Notes)),
            "page.piano",
            None,
        ),
        (
            "the launcher",
            |a| a.action(Tab(Page::Tools(9))),
            "page.launcher",
            None,
        ),
        (
            "the mixer",
            |a| a.layout_show(layout::Kind::Mix),
            "page.mixer",
            None,
        ),
        (
            "the inspector",
            |a| a.perform(index("view.inspect")),
            "panel.inspector",
            None,
        ),
        (
            "a curve",
            |a| a.action(Tab(Page::Tools(10))),
            "page.automation",
            None,
        ),
        (
            "the canvas",
            |a| a.action(Tab(Page::Tools(11))),
            "page.modular",
            None,
        ),
        (
            "devices",
            |a| a.action(Tab(Page::Devices)),
            "page.devices",
            None,
        ),
        (
            "a command in the palette",
            |a| {
                keys(a, "Ctrl+K")?;
                a.type_text("export stems").or(Ok(()))
            },
            "page.exchange",
            Some("file.export-parts"),
        ),
        (
            "a shortcut in its list",
            |a| {
                keys(a, "Ctrl+F8")?;
                a.type_text("transport loop")
            },
            "page.transport",
            None,
        ),
    ];
    let mut bad = vec![];
    for (what, way, want, line) in ways {
        let mut a = song()?;
        way(&mut a).with_context(|| what.to_string())?;
        see(&mut a);
        keys(&mut a, "Shift+F1")?;
        let own = english().topic(topic(&a)).is_some();
        assert!(own, "{what}: {} has no text", topic(&a));
        if topic(&a) != *want || line.is_some() && row(&a) != *line {
            bad.push(format!(
                "{what}: {} {:?}, not {want} {line:?}",
                topic(&a),
                row(&a)
            ));
        }
        // It has the keys until it is closed, and leaves the page as it was.
        assert_eq!(a.layers(), [Context::Help, Context::Global], "{what}");
        see(&mut a);
        keys(&mut a, "Esc")?;
        assert!(a.desk.help.panel.is_none(), "{what}");
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    Ok(())
}
#[test]
fn the_panel_tells_about_whatever_is_under_the_pointer() -> Result<()> {
    let ways: &[(&str, Way, Action, &str)] = &[
        ("transport", |_| Ok(()), Play, "page.transport"),
        ("a clip", |_| Ok(()), Clip(0, 0), "page.clips"),
        ("a track", |_| Ok(()), Volume(0), "panel.track-head"),
        ("a tab", |_| Ok(()), Tab(Page::Mixer), "page.mixer"),
        ("a page key", |_| Ok(()), Tab(Page::Tools(5)), "page.inserts"),
        (
            "a knob of an insert",
            |a| a.action(Tab(Page::Devices)),
            Amount(0),
            "insert.Filter",
        ),
        (
            "a fader",
            |a| a.layout_show(layout::Kind::Mix),
            Volume(0),
            "page.mixer",
        ),
        (
            "a slot",
            |a| a.action(Tab(Page::Tools(9))),
            Grid(launch::Part::Cell(0, 0)),
            "page.launcher",
        ),
        (
            "the notes",
            |a| a.action(Tab(Page::Notes)),
            Roll(roll::Part::Grid),
            "page.piano",
        ),
        (
            "velocities",
            |a| a.action(Tab(Page::Notes)),
            Roll(roll::Part::Velocity),
            "page.velocity",
        ),
    ];
    for (what, way, action, want) in ways {
        let mut a = song()?;
        way(&mut a)?;
        point(&mut a, *action);
        keys(&mut a, "Shift+F1")?;
        assert_eq!(topic(&a), *want, "{what}");
        see(&mut a);
        // The same key on the same thing closes it.
        keys(&mut a, "Shift+F1")?;
        assert!(a.desk.help.panel.is_none(), "{what}");
        assert!(a.layers()[0] != Context::Help);
    }
    // After a key the focus counts again, until the pointer moves.
    let mut a = song()?;
    a.show_control(Sheet::Session, "Timeline", "Tempo")?;
    point(&mut a, Play);
    keys(&mut a, "Tab Shift+F1")?;
    assert_eq!(topic(&a), "page.session");
    Ok(())
}

/// A track with a selector of two instruments, the second of which goes through
/// a split with a device in its upper band, and with effects on its notes.
fn nested() -> Result<Studio> {
    use crate::{
        session::{notefx::Kind as Note, rig::Kind as Rig},
        studio::nest::edits::{New, Where},
    };
    let mut a = song()?;
    let own = a.now.session.tracks[0].sequence()?;
    a.now.session.tracks[0].lane.sequence = Some(own);
    a.now.track = 0;
    a.tree_enter()?;
    a.nest_add(New::Rig(Rig::Selector), Where::Behind)?;
    a.nest_add(New::Layer, Where::Behind)?;
    a.nest_add(New::Module(Sounds::TwoWay), Where::Behind)?;
    let row = a.chosen_device().context("nothing was added")?;
    let nest::tree::Item::Module(id) = row.item else {
        anyhow::bail!("another device");
    };
    a.tree_go(row.way, nest::tree::Item::Chain(id, 1));
    a.nest_add(New::Module(Sounds::Drive), Where::Inside)?;
    a.tree_go(Default::default(), nest::tree::Item::Rig);
    a.nest_add(New::Notes(Note::Layers), Where::Behind)?;
    a.tree_enter()?;
    see(&mut a);
    Ok(a)
}
#[test]
fn the_help_knows_devices_in_devices_at_any_depth() -> Result<()> {
    use nest::{page::Knob, Part as Nested};
    let mut a = nested()?;
    a.now.session.tracks[0].lane.chain.clear();
    see(&mut a);
    // Every row of the list, with the keys and under the pointer.
    let mut seen = BTreeSet::new();
    keys(&mut a, "Home")?;
    for i in 0..a.tree().len() {
        assert_eq!(a.help_focus(), Some(Action::Nest(Nested::Row(i))));
        assert_eq!(a.layers()[0], Context::Tree);
        keys(&mut a, "Shift+F1")?;
        let told = topic(&a).to_string();
        assert!(english().topic(&told).is_some(), "{told}");
        assert_eq!(a.help_of(Action::Nest(Nested::Row(i))).topic, told);
        seen.insert(told);
        keys(&mut a, "Esc Down")?;
    }
    for want in [
        "container.Selector",
        "device.TwoWay",
        "device.Drive",
        "notefx.Layers",
        "page.midi",
    ] {
        assert!(seen.contains(want), "{want}: {seen:?}");
    }
    // A note comes for a row, and names the key of the list as it is now.
    let about = a.nest_about(Nested::Row(0));
    assert!(about.contains("Ctrl+Shift+1"), "{about}");
    let i = index("nest.focus");
    let chord = keymap::Chord::parse("Ctrl+Alt+Shift+F9").unwrap();
    a.desk.map.bind(i, chord, false, keymap::Clash::Take)?;
    let about = a.nest_about(Nested::Row(0));
    assert!(about.contains("Ctrl+Alt+Shift+F9"), "{about}");
    a.desk.map.reset(i, keymap::Clash::Take)?;
    // The container page: its own settings, and those of a layer.
    a.perform(index("nest.container"))?;
    see(&mut a);
    for (group, label, want, row) in [
        (
            "Mix and choice",
            "Choose by",
            "container.Selector",
            "/Choose by",
        ),
        ("Mix and choice", "Gain", "container.Selector", "/Gain"),
        ("Layer", "Level", "page.container", "container.layer.level"),
        (
            "Notes it plays",
            "Highest key",
            "page.container",
            "container.notes-it-plays.highest-key",
        ),
        (
            "Container",
            "Type",
            "page.container",
            "container.container.type",
        ),
    ] {
        a.show_control(Sheet::Container, group, label)?;
        see(&mut a);
        keys(&mut a, "Shift+F1")?;
        assert_eq!((topic(&a), self::row(&a)), (want, Some(row)), "{label}");
        see(&mut a);
        keys(&mut a, "Esc")?;
    }
    for (knob, row) in [
        (Knob::Name, "container.layer.layer"),
        (Knob::Pan, "container.layer.pan"),
        (Knob::Solo, "container.layer.solo"),
    ] {
        let place = a.help_of(Action::Nest(Nested::Strip(1, knob)));
        assert_eq!(place, Place::row("page.container", row));
    }
    // Every spot of these pages has a text.
    for id in [
        "nest.focus",
        "nest.container",
        "go.note-effects",
        "go.device",
    ] {
        a.perform(index(id))?;
        see(&mut a);
        for h in a.hits.clone() {
            let place = a.help_of(h.action);
            let there = english().topic(&place.topic).is_some();
            assert!(there, "{id}: {:?} is told in {place:?}", h.action);
        }
    }
    // Show me finds a device wherever it is.
    let whole = bytes(&a)?;
    for (id, name) in [
        ("device.Drive", Sounds::Drive),
        ("device.TwoWay", Sounds::TwoWay),
    ] {
        let mut b = nested()?;
        b.tree_go(Default::default(), nest::tree::Item::Rig);
        b.help_open(Place::topic(id));
        keys(&mut b, "Ctrl+Enter")?;
        let shown = b.sound_at().1.map(|m| m.kind);
        assert_eq!((shown, b.tab), (Some(name), Page::Tools(6)), "{id}");
        assert_eq!(b.way().path().len(), 1);
    }
    let mut b = nested()?;
    b.help_open(Place::topic("container.Selector"));
    keys(&mut b, "Ctrl+Enter")?;
    assert!(b.container_open());
    b.help_open(Place::topic("notefx.Layers"));
    keys(&mut b, "Ctrl+Enter")?;
    let shown = b.note_device().map(|d| d.device.kind);
    assert_eq!(shown, Some(crate::session::notefx::Kind::Layers));
    // One that is not there: the list of new devices has it ready.
    b.help_open(Place::topic("container.Corners"));
    keys(&mut b, "Ctrl+Enter")?;
    let p = b.desk.palette.as_ref().context("no list")?;
    assert_eq!(p.rows[p.at].name, "XY instrument");
    keys(&mut b, "Esc")?;
    b.help_open(Place::topic("page.device-list"));
    keys(&mut b, "Ctrl+Enter")?;
    assert!(b.tree_ready());
    assert!(bytes(&a)? == whole);
    Ok(())
}

/// Every spot of every page has a topic with a text, whatever is drawn there.
#[test]
fn no_spot_on_any_page_is_without_a_topic() -> Result<()> {
    let mut a = song()?;
    a.now.session.tracks[0].lane.sound.enabled = true;
    let mut count = 0;
    let mut topics = BTreeSet::new();
    let mut rows: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut look_at = |a: &mut Studio| {
        see(a);
        for h in a.hits.clone() {
            let place = a.help_of(h.action);
            let t = english().topic(&place.topic);
            assert!(t.is_some(), "{:?} is told in {place:?}", h.action);
            if let Some(row) = &place.row {
                let all = rows.entry(place.topic.clone()).or_insert_with(|| {
                    let all = Texts::default().article(&place).pieces;
                    all.into_iter().filter_map(|p| p.0).collect()
                });
                assert!(
                    all.contains(row),
                    "{:?}: {} has no row {row}",
                    h.action,
                    place.topic
                );
            }
            topics.insert(place.topic);
            count += 1;
        }
    };
    for tab in [Page::Devices, Page::Mixer, Page::Notes] {
        a.action(Tab(tab))?;
        look_at(&mut a);
    }
    for k in 0..=11 {
        a.action(Tab(Page::Tools(k)))?;
        look_at(&mut a);
    }
    for id in [
        "go.audio-device",
        "view.inspect",
        "view.mix",
        "help.shortcuts",
        "help.palette",
        "help.manual",
        "help.keys",
        "file.library",
        "browser.popup",
    ] {
        let mut a = song()?;
        a.perform(index(id))?;
        look_at(&mut a);
    }
    // Every page that a topic can open, and every instrument.
    for (_, id) in pages::WAYS {
        let mut a = song()?;
        // Some take two actions, one after the other.
        if id
            .split(' ')
            .try_for_each(|id| a.perform(index(id)))
            .is_ok()
        {
            look_at(&mut a);
        }
    }
    for kind in Plays::ALL {
        let mut a = song()?;
        plays(&mut a, kind)?;
        for _ in 0..12 {
            look_at(&mut a);
            a.adjust(0, 1)?;
            a.refresh_tools(740.);
        }
    }
    println!("{count} spots lead to {} topics", topics.len());
    assert!(topics.len() > 45, "{topics:?}");
    Ok(())
}

#[test]
fn links_back_forward_and_scrolling_work_from_the_keyboard() -> Result<()> {
    let mut a = song()?;
    a.help_open(Place::topic("device.Gain"));
    see(&mut a);
    let links = a.desk.help.panel.as_ref().unwrap().reader.links();
    assert!(links.len() >= 3, "{links:?}");
    keys(&mut a, "Tab Enter")?;
    assert_eq!(topic(&a), links[0]);
    see(&mut a);
    keys(&mut a, "Alt+Left")?;
    assert_eq!(topic(&a), "device.Gain");
    keys(&mut a, "Alt+Right")?;
    assert_eq!(topic(&a), links[0]);
    keys(&mut a, "Backspace")?;
    // Backwards from the start, the last link comes first.
    keys(&mut a, "Shift+Tab Enter")?;
    assert_eq!(topic(&a), *links.last().unwrap());
    // Nothing further on, and it says so.
    keys(&mut a, "Alt+Right")?;
    assert!(a.status.contains("last topic"), "{}", a.status);

    // A long text scrolls, and the place is kept on the way back.
    a.help_open(Place::topic("instrument.Polysynth"));
    look(&mut a, SMALL);
    let at = |a: &Studio| a.desk.help.panel.as_ref().unwrap().reader.scroll.get();
    keys(&mut a, "Down Down Page_Down")?;
    look(&mut a, SMALL);
    let there = at(&a);
    assert!(there > 200., "{there}");
    keys(&mut a, "Shift+Tab")?;
    look(&mut a, SMALL);
    let far = at(&a);
    assert!(far > there, "the link at the end is in view");
    keys(&mut a, "Enter")?;
    look(&mut a, SMALL);
    assert_eq!(at(&a), 0.);
    keys(&mut a, "Alt+Left")?;
    look(&mut a, SMALL);
    assert_eq!(at(&a), far);
    keys(&mut a, "Home")?;
    look(&mut a, SMALL);
    assert_eq!(at(&a), 0.);
    keys(&mut a, "End")?;
    look(&mut a, SMALL);
    let r = &a.desk.help.panel.as_ref().unwrap().reader;
    assert!(r.limit.get() > 0. && r.scroll.get() == r.limit.get());

    // Every link that is drawn can be clicked, too.
    a.help_open(Place::topic("device.Gain"));
    click(&mut a, Action::Help(Part::Link(0)))?;
    assert_eq!(topic(&a), links[0]);
    click(&mut a, Action::Help(Part::Do(Key::Back)))?;
    assert_eq!(topic(&a), "device.Gain");
    click(&mut a, Action::Help(Part::Do(Key::Close)))?;
    assert!(a.desk.help.panel.is_none());
    Ok(())
}

#[test]
fn the_panel_follows_goes_aside_and_changes_its_width() -> Result<()> {
    let mut a = song()?;
    let settings = |a: &Studio| (a.prefs.set.help_width, a.prefs.set.help_side);
    a.show_control(Sheet::Session, "Timeline", "Tempo")?;
    keys(&mut a, "Shift+F1")?;
    see(&mut a);
    // Pinned, it gives the keys back and goes with the focus.
    keys(&mut a, "Alt+Enter")?;
    assert!(a.layers()[0] != Context::Help);
    keys(&mut a, "F4")?;
    see(&mut a);
    a.tick()?;
    assert_eq!(topic(&a), "page.midi");
    keys(&mut a, "F9")?;
    see(&mut a);
    a.tick()?;
    assert_eq!(topic(&a), "page.time");
    // Its key takes it back to the keyboard.
    keys(&mut a, "Shift+F1")?;
    assert_eq!(a.layers()[0], Context::Help);
    keys(&mut a, "Alt+Enter")?;
    // The edge sizes it, within limits, and keys do the same.
    see(&mut a);
    let (w, _) = settings(&a);
    let (x, y) = middle(find(&a, Action::Help(Part::Edge)));
    drag(&mut a, (x, y), (x - 60., y))?;
    let right = a.desk.help.panel.as_ref().unwrap().right;
    let want = if right { w + 60 } else { w - 60 };
    assert_eq!(settings(&a).0, want);
    keys(&mut a, "Shift+Right")?;
    assert_eq!(settings(&a).0, want - 20);
    for _ in 0..40 {
        keys(&mut a, "Shift+Left")?;
    }
    assert_eq!(settings(&a).0, *WIDTHS.end());
    // At any width it leaves half of a small window.
    look(&mut a, SMALL);
    let h = find(&a, Action::Help(Part::Panel));
    assert!(h.w <= SMALL.0 as f32 / 2.);
    keys(&mut a, "Alt+Home")?;
    assert_eq!(a.desk.help.panel.as_ref().unwrap().right, !right);
    keys(&mut a, "Esc")?;

    // It never opens over the control that it is asked about.
    a.prefs.set = Default::default();
    let mut both = BTreeSet::new();
    for size in SIZES {
        for k in 0..8 {
            a.action(Tab(Page::Tools(k)))?;
            look(&mut a, size);
            let controls: Vec<Hit> = a
                .hits
                .iter()
                .filter(|h| matches!(h.action, Tool(_)))
                .copied()
                .collect();
            for h in controls {
                let (x, y) = middle(h);
                a.motion(x, y);
                keys(&mut a, "Shift+F1")?;
                look(&mut a, size);
                let p = find(&a, Action::Help(Part::Panel));
                assert!(
                    p.x >= h.x + h.w || p.x + p.w <= h.x,
                    "{:?} at {size:?}",
                    h.action
                );
                both.insert(a.desk.help.panel.as_ref().unwrap().right);
                keys(&mut a, "Esc")?;
                look(&mut a, size);
            }
        }
    }
    assert_eq!(both.len(), 2, "one side was enough");
    Ok(())
}

/// Nothing of the panel or the manual goes past the window or over another
/// part, in every theme, row size and scale.
#[test]
fn the_help_fits_every_window_theme_and_scale() -> Result<()> {
    let mut a = song()?;
    let topics = [
        "page.piano",
        "module.Oscillator",
        "device.EqPlus",
        "tour.saving",
        "guide.window",
    ];
    for theme in Theme::ALL {
        a.prefer(|s| s.theme = theme);
        for size in [(1160, 740), (1440, 900), (2560, 1400)] {
            for id in topics {
                a.help_open(Place::topic(id));
                look(&mut a, size);
                inside(&a, size, id);
                a.desk.help.panel = None;
            }
            for command in ["help.manual", "help.keys"] {
                a.perform(index(command))?;
                look(&mut a, size);
                inside(&a, size, command);
                a.desk.help.manual = None;
            }
        }
    }
    // Text is cut at other places on a screen with more pixels.
    a.help_open(Place::topic("page.piano"));
    for scale in [1., 1.25, 1.5, 2.] {
        let (w, h) = (1160f32, 740f32);
        let size = ((w * scale) as i32, (h * scale) as i32);
        let mut surface = skia_safe::surfaces::raster_n32_premul(size).unwrap();
        a.tick()?;
        a.refresh_tools(h);
        surface.canvas().scale((scale, scale));
        let mut hits = vec![];
        let mut d = crate::paint::Draw {
            canvas: surface.canvas(),
            fonts: &fonts(),
            hits: &mut hits,
            sx: scale,
            sy: scale,
        };
        crate::workspace::draw(&mut d, &a.view(), w, h);
        a.hits = hits;
        inside(&a, (1160, 740), "scale");
        // Edges lie on whole pixels.
        let p = find(&a, Action::Help(Part::Panel));
        assert!((p.x * scale).fract().abs() < 0.01, "{} at {scale}", p.x);
    }
    Ok(())
}
fn inside(a: &Studio, (w, h): (u32, u32), what: &str) {
    let mine =
        |h: &&Hit| matches!(h.action, Action::Help(p) if !matches!(p, Part::Shade | Part::Edge));
    let all: Vec<&Hit> = a.hits.iter().filter(mine).collect();
    let whole = all
        .iter()
        .find(|h| h.action == Action::Help(Part::Panel))
        .expect("no help");
    for p in &all {
        let out = p.x < whole.x - 4.
            || p.y < whole.y - 1.
            || p.x + p.w > whole.x + whole.w + 4.
            || p.y + p.h > whole.y + whole.h + 1.;
        assert!(!out, "{what} at {w}x{h}: {p:?} is outside of {whole:?}");
    }
    assert!(whole.x >= 0. && whole.x + whole.w <= w as f32 + 0.5);
    assert!(whole.y >= 0. && whole.y + whole.h <= h as f32 + 0.5);
    // Buttons and rows do not lie on each other.
    let small: Vec<&&Hit> = all
        .iter()
        .filter(|h| matches!(h.action, Action::Help(Part::Do(_) | Part::Row(_))))
        .collect();
    for (i, p) in small.iter().enumerate() {
        for q in &small[i + 1..] {
            let apart = p.x + p.w <= q.x + 0.1
                || q.x + q.w <= p.x + 0.1
                || p.y + p.h <= q.y + 0.1
                || q.y + q.h <= p.y + 0.1;
            assert!(apart, "{what} at {w}x{h}: {p:?} is on {q:?}");
        }
    }
}

// -------------------------------------------------------------- the manual

#[test]
fn a_search_finds_the_best_topic_first() {
    let index = search::Index::new(&Texts::default());
    let known = [
        ("compressor", "device.CompPlus", None),
        ("delay", "device.DelayPlus", None),
        ("reverb", "device.Reverb", None),
        ("piano roll", "page.piano", None),
        ("oscillator", "module.Oscillator", None),
        ("mixer", "page.mixer", None),
        ("launcher", "page.launcher", None),
        ("arpeggiator", "notefx.Arpeggiator", None),
        ("sampler", "page.sampler", None),
        ("multisampler", "instrument.Sampler", None),
        (
            "export stems",
            "page.export",
            Some("export.export.export-stems"),
        ),
    ];
    for (query, want, line) in known {
        let found = index.find(query);
        let first = &found
            .first()
            .unwrap_or_else(|| panic!("{query} is nowhere"))
            .place;
        let list: Vec<_> = found.iter().take(5).map(|f| (&f.title, &f.place)).collect();
        assert_eq!(first.topic, want, "{query}: {list:#?}");
        assert!(
            line.is_none_or(|l| first.row.as_deref() == Some(l)),
            "{query}: {list:#?}"
        );
    }
    // The name of a setting finds it in every device that has it.
    let found = index.find("feedback");
    let delays = found
        .iter()
        .filter(|f| f.place.row.as_deref() == Some("/Feedback"));
    assert!(delays.count() > 3);
    // Words that are only in a text find it after everything by name.
    let found = index.find("headphones");
    assert!(!found.is_empty());
    assert!(index.find("zzqqzz").is_empty());
    // Capitals and spaces around do not matter.
    assert_eq!(index.find("  ReVerb ")[0], index.find("reverb")[0]);
    // Each letter on the way finds something.
    for n in 1..="compressor".len() {
        assert!(!index.find(&"compressor"[..n]).is_empty());
    }
}

#[test]
fn the_manual_is_read_and_searched_by_keys_alone() -> Result<()> {
    let mut a = song()?;
    keys(&mut a, "Shift+F8")?;
    see(&mut a);
    assert_eq!(a.layers(), [Context::Manual, Context::Global]);
    // The contents have every area, and open one at a time.
    let areas = |a: &Studio| -> Vec<String> {
        let area = |e: &Entry| match e {
            Entry::Area(n) => Some(n.clone()),
            _ => None,
        };
        book(a).rows.iter().filter_map(area).collect()
    };
    assert!(areas(&a).len() >= 9, "{:?}", areas(&a));
    keys(&mut a, "Left Down Enter Down")?;
    let second = areas(&a)[1].clone();
    assert_eq!(book(&a).open.as_ref(), Some(&second));
    let Some(Entry::Found(f)) = book(&a).chosen() else {
        panic!("no topic below the area");
    };
    assert_eq!(f.place, book(&a).reader.place);
    // Letters search, space and all, and the best is read at once.
    a.type_text("piano roll")?;
    assert_eq!(book(&a).reader.place.topic, "page.piano");
    see(&mut a);
    assert!(a.play.is_none());
    keys(&mut a, "Tab Enter")?;
    let there = book(&a).reader.place.topic.clone();
    assert_ne!(there, "page.piano");
    keys(&mut a, "Alt+Left")?;
    assert_eq!(book(&a).reader.place.topic, "page.piano");
    keys(&mut a, "Ctrl+Backspace")?;
    assert!(book(&a).query.is_empty() && areas(&a).len() >= 9);
    keys(&mut a, "Esc")?;
    assert!(a.desk.help.manual.is_none());
    // Clicks do the same.
    keys(&mut a, "Shift+F8")?;
    a.type_text("compressor")?;
    click(&mut a, Action::Help(Part::Row(1)))?;
    assert_eq!(book(&a).at, 1);
    see(&mut a);
    a.press(3., 3.)?;
    a.release()?;
    assert!(a.desk.help.manual.is_none(), "a click beside it closes it");
    Ok(())
}

#[test]
fn show_me_goes_to_the_thing_and_changes_nothing() -> Result<()> {
    let mut a = song()?;
    let before = bytes(&a)?;
    let mut reached = 0;
    let mut refused = vec![];
    for t in search::topics(&Texts::default()) {
        let mut a = song()?;
        a.help_open(Place::topic(&t.id));
        see(&mut a);
        if target(&Place::topic(&t.id)).is_none() {
            keys(&mut a, "Ctrl+Enter")?;
            assert!(
                a.status.contains("nothing to open"),
                "{}: {}",
                t.id,
                a.status
            );
            continue;
        }
        match keys(&mut a, "Ctrl+Enter") {
            Ok(()) => reached += 1,
            // Pages about clips that have to be selected first.
            Err(_) if ["page.layers", "page.stretch-modes"].contains(&&*t.id) => {}
            Err(e) => refused.push(format!("{}: {e:#}", t.id)),
        }
        if a.play.is_some() {
            a.action(Stop)?;
        }
        see(&mut a);
        assert!(!a.dirty() && steps(&a) == 0, "{} changed the project", t.id);
        // Writing it down takes a while, so only some are looked at closely.
        if reached % 25 == 0 {
            assert!(bytes(&a)? == before, "{} changed the project", t.id);
        }
    }
    println!(
        "{reached} things shown, {} not reachable now: {refused:#?}",
        refused.len()
    );
    assert!(reached > 480 && refused.len() < 3);

    // One control, with the focus on it and a mark around it.
    a.help_open(Place::row("page.session", "session.timeline.tempo"));
    keys(&mut a, "Ctrl+Enter")?;
    let tool = a.panel.focus.context("no focus")?;
    assert_eq!(a.panel.tools[tool].label, "Tempo");
    assert_eq!(a.desk.help.mark, Some(Tool(tool)));
    assert_eq!(a.layers()[0], Context::Sheet(Sheet::Session));
    keys(&mut a, "Tab")?;
    assert!(a.desk.help.mark.is_none());
    // A device that is not there yet: the control that adds it.
    a.help_open(Place::topic("device.Reverb"));
    keys(&mut a, "Ctrl+Enter")?;
    let tool = a.panel.focus.context("no focus")?;
    assert_eq!(a.panel.tools[tool].label, "Add or remove");
    assert!(a.status.contains("Reverb"), "{}", a.status);
    // The part of a page that has the control, and the page a topic is about.
    for (id, group, label) in [
        ("page.audio-device", "Device", "Buffer size"),
        ("page.audio-set", "The set", "Add a device"),
        ("page.audio-check", "Limits of the user", "Open files"),
        ("page.audio-monitors", "For all", "Dim by"),
        ("page.audio-connectors", "Connector", "Width"),
        ("page.audio-hardware", "Test signal", "Comes back on"),
        ("page.audio-used", "Audio", "Clashes"),
        ("page.audio-missing", "Audio", "Missing"),
    ] {
        let c = controls::find(Sheet::Wires, group, label).context(label)?;
        a.help_open(Place::row(id, c.id()));
        keys(&mut a, "Ctrl+Enter")?;
        let tool = a.panel.focus.context("no focus")?;
        assert_eq!(a.panel.tools[tool].label, label);
        assert_eq!(a.desk.help.mark, Some(Tool(tool)), "{id}");
        assert_eq!(pages::of_face(a.wires_face()), id);
        a.help_open(Place::topic(id));
        a.open_settings()?;
        keys(&mut a, "Ctrl+Enter")?;
        assert_eq!(a.sheet(), Some(Sheet::Wires), "{id}");
        assert_eq!(pages::of_face(a.wires_face()), id);
    }
    assert!(!a.dirty() && steps(&a) == 0);
    // An action: the palette has it ready.
    keys(&mut a, "Alt+Shift+Q")?;
    a.type_text("write key list")?;
    keys(&mut a, "Ctrl+Enter")?;
    let p = a.desk.palette.as_ref().context("no palette")?;
    assert_eq!(p.rows[p.at].name, "Write key list");
    Ok(())
}

// ------------------------------------------------------- the key reference

fn listed(rows: &[Entry]) -> Vec<usize> {
    let one = |e: &Entry| match e {
        Entry::Command(i) => Some(*i),
        _ => None,
    };
    rows.iter().filter_map(one).collect()
}
/// The commands that the key reference has on show.
pub(in crate::studio) fn rows(a: &Studio) -> Vec<usize> {
    listed(&book(a).rows)
}
#[test]
fn the_key_reference_is_the_registry_with_the_keys_of_now() -> Result<()> {
    let mut a = song()?;
    let list = &registry().list;
    let whole = listed(&book::commands(&a.desk.map, "", None));
    let once: BTreeSet<usize> = whole.iter().copied().collect();
    assert_eq!(once.len(), whole.len(), "an action is there twice");
    for (i, c) in list.iter().enumerate() {
        // Only the other direction of a control is told with the control.
        let lower = matches!(c.run, Run::Control(_, _, _, -1)) && a.desk.map.keys(i).is_empty();
        assert_eq!(once.contains(&i), !lower, "{}", c.id);
    }
    // Every heading has what is below it.
    let mut under = String::new();
    for e in book::commands(&a.desk.map, "", None) {
        match e {
            Entry::Group(name) => under = name,
            Entry::Command(i) => assert!(under.contains(list[i].context.name()), "{under}"),
            _ => {}
        }
    }
    // Only keys that work here, and all of them.
    keys(&mut a, "Alt+Shift+Q")?;
    let below = a.layers_below();
    keys(&mut a, "Ctrl+F")?;
    see(&mut a);
    let mut want = BTreeSet::new();
    for i in 0..list.len() {
        let works = |k: &Chord| a.desk.map.find(&below, *k) == Some(i);
        if a.desk.map.keys(i).iter().any(works) {
            want.insert(i);
        }
    }
    let here: BTreeSet<usize> = listed(&book(&a).rows).into_iter().collect();
    assert_eq!(here, want);
    assert!(here.contains(&index("transport.play")) && !here.contains(&index("notes.insert")));
    keys(&mut a, "Ctrl+F Esc")?;

    // Another key is there at once: in the reference, in a text and in files.
    let play = index("transport.play");
    let new = Chord::parse("Ctrl+Alt+F5").unwrap();
    a.desk.map.clear(play)?;
    a.desk.map.bind(play, new, false, Clash::Ask)?;
    let (txt, html) = export::reference(&a.desk.help.texts, &a.desk.map);
    let name = &list[play].name;
    assert!(txt.contains(&format!("{name}: Ctrl+Alt+F5\n")), "{name}");
    assert!(html.contains("<kbd>Ctrl+Alt+F5</kbd>"));
    keys(&mut a, "Alt+Shift+Q")?;
    a.type_text("ctrl+alt+f5")?;
    assert_eq!(listed(&book(&a).rows).first(), Some(&play));
    // Enter reads about it.
    keys(&mut a, "Enter")?;
    assert_eq!(
        book(&a).reader.place,
        Place::row("page.transport", "transport.play")
    );
    Ok(())
}

// ------------------------------------------------------------------- files

#[test]
fn the_written_files_are_complete_and_say_nothing_about_the_computer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("My manual");
    let mut a = song()?;
    a.file = Some(dir.path().join("Secret song.tcs"));
    a.help_write(folder.to_str().unwrap())?;
    let mut names: Vec<_> = fs::read_dir(&folder)?
        .flatten()
        .map(|e| short(&e.path()))
        .collect();
    names.sort();
    let mut want = export::FILES.map(String::from).to_vec();
    want.sort();
    assert_eq!(names, want, "nothing else is left there");
    let files = export::FILES.map(|n| fs::read_to_string(folder.join(n)).unwrap());
    let [txt, html, keys_txt, keys_html] = &files;
    let texts = Texts::default();
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    // Everything is there in the order of the contents.
    fn next(rest: &mut &str, what: &str) {
        let at = rest
            .find(what)
            .unwrap_or_else(|| panic!("not there: {what}"));
        *rest = &rest[at + what.len()..];
    }
    let (plain_txt, plain_keys) = (flat(txt), flat(keys_txt));
    let (mut manual, mut list) = (plain_txt.as_str(), plain_keys.as_str());
    for t in search::topics(&texts) {
        next(&mut manual, &texts.title(&t.id));
        assert!(
            html.contains(&format!("<section id=\"{}\">", t.id)),
            "{}",
            t.id
        );
        for (_, p) in texts.article(&Place::topic(&t.id)).pieces {
            let said = match &p {
                Piece::Setting { name, range, .. } if !range.is_empty() => {
                    format!("{name} ({range})")
                }
                Piece::Text(all) => article::plain(&texts, &a.desk.map, all),
                Piece::Command { about, .. } => about.clone(),
                _ => continue,
            };
            next(&mut manual, &flat(&said));
        }
    }
    for (i, c) in registry().list.iter().enumerate() {
        if matches!(c.run, Run::Control(_, _, _, -1)) && a.desk.map.keys(i).is_empty() {
            continue;
        }
        let k: Vec<_> = a.desk.map.keys(i).iter().map(|k| k.to_string()).collect();
        let k = if k.is_empty() {
            "-".into()
        } else {
            k.join(", ")
        };
        next(&mut list, &flat(&format!("{}: {k}", c.name)));
    }
    // Links within a page lead somewhere, and it needs nothing else.
    for page in [html, keys_html] {
        for link in page.split("href=\"").skip(1) {
            let to = link.split('"').next().unwrap();
            let id = to
                .strip_prefix('#')
                .unwrap_or_else(|| panic!("{to} leads out of the page"));
            assert!(page.contains(&format!("id=\"{id}\"")), "{id}");
        }
        for out in ["http:", "https:", "src=", "<script", "@import", "url("] {
            assert!(!page.contains(out), "{out}");
        }
        for tag in ["section", "table", "ul", "dl", "p", "h3", "tr", "kbd", "a"] {
            let open = page.matches(&format!("<{tag}>")).count()
                + page.matches(&format!("<{tag} ")).count();
            assert_eq!(open, page.matches(&format!("</{tag}>")).count(), "<{tag}>");
        }
    }
    // Folders, the user and the project are nobody's business.
    let mut private: Vec<String> = ["HOME", "USER", "LOGNAME", "HOSTNAME", "PWD", "TMPDIR"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .filter(|v| v.len() > 6)
        .collect();
    private.push(dir.path().display().to_string());
    private.extend(["Secret song", "/home/", "/tmp/", "/Users/", ":\\"].map(String::from));
    for (name, text) in export::FILES.iter().zip(&files) {
        for p in &private {
            assert!(!text.contains(p.as_str()), "{name} has {p}");
        }
        assert!(text.lines().count() > 500, "{name}");
    }
    // Text folds before it gets too wide to read, except for long names.
    assert!(txt
        .lines()
        .chain(keys_txt.lines())
        .all(|l| l.chars().count() <= 100));
    println!("{:?} bytes", files.each_ref().map(|f| f.len()));

    // It is asked for in the program, with a folder to change.
    let mut a = empty();
    a.enter(entry::What::Manual, "", String::new(), "");
    a.type_text(folder.to_str().unwrap())?;
    fs::write(folder.join("mine.txt"), "Mine")?;
    keys(&mut a, "Enter")?;
    assert!(
        a.status.starts_with("Manual and keys written"),
        "{}",
        a.status
    );
    assert_eq!(fs::read_to_string(folder.join("mine.txt"))?, "Mine");
    assert_eq!(&fs::read_to_string(folder.join("manual.txt"))?, txt);
    assert!(a.help_write("relative/folder").is_err() && a.help_write("").is_err());
    Ok(())
}

// ------------------------------------------------------------------- hints

fn over(a: &Hit, b: &Hit) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}
/// What the note changed on the screen: a frame around those pixels.
fn note(a: &mut Studio, size: (u32, u32)) -> Option<Hit> {
    let shown = a.desk.help.hint.shown;
    a.desk.help.hint.shown = None;
    let hints = std::mem::replace(&mut a.prefs.set.hints, Hints::Off);
    let without = look(a, size);
    a.prefs.set.hints = hints;
    a.desk.help.hint.shown = shown;
    a.hint_wait_over();
    let with = look(a, size);
    let mut found: Option<(i32, i32, i32, i32)> = None;
    for y in 0..size.1 as i32 {
        for x in 0..size.0 as i32 {
            if with.get_color((x, y)) != without.get_color((x, y)) {
                let f = found.unwrap_or((x, y, x, y));
                found = Some((f.0.min(x), f.1.min(y), f.2.max(x), f.3.max(y)));
            }
        }
    }
    found.map(|(x, y, r, b)| Hit {
        action: Action::Help(Part::Card),
        x: x as f32,
        y: y as f32,
        w: (r - x + 1) as f32,
        h: (b - y + 1) as f32,
    })
}
#[test]
fn a_note_comes_after_a_while_and_never_covers_its_control() -> Result<()> {
    let mut a = song()?;
    a.desk.help.live = true;
    for size in SIZES {
        for k in [0, 1, 2, 3, 5, 6, 8] {
            a.action(Tab(Page::Tools(k)))?;
            look(&mut a, size);
            let some = a.hits.iter().filter(|h| {
                matches!(
                    h.action,
                    Tool(_) | Play | Record | Save | Volume(_) | Mute(_) | Pan(_) | Tab(_)
                )
            });
            let some: Vec<Hit> = some.copied().step_by(5).collect();
            for h in some {
                // Moving on, nothing is left of the last one.
                a.motion(1., size.1 as f32 - 1.);
                look(&mut a, size);
                let (x, y) = middle(h);
                a.motion(x, y);
                look(&mut a, size);
                if a.hover != Some(h.action) {
                    continue;
                }
                assert!(a.desk.help.hint.shown.is_none(), "it came at once");
                assert!(a.animating(), "nobody would draw it");
                a.hint_wait_over();
                look(&mut a, size);
                assert_eq!(a.desk.help.hint.shown, Some(h.action));
                if let Some(n) = note(&mut a, size) {
                    assert!(!over(&n, &h), "{n:?} lies over {h:?} at {size:?}");
                }
            }
        }
    }
    Ok(())
}
/// The rows of the inspector are handled alike. The note says first what one is.
#[test]
fn a_note_says_what_a_row_of_the_inspector_is() -> Result<()> {
    let mut a = song()?;
    a.desk.help.live = true;
    for size in SIZES {
        a.motion(1., size.1 as f32 - 1.);
        look(&mut a, size);
        let rows: Vec<Hit> = a
            .hits
            .iter()
            .filter(|h| matches!(h.action, Action::Inspect(inspector::Part::Row(_))))
            .copied()
            .collect();
        assert!(rows.len() > 10, "{} rows at {size:?}", rows.len());
        for h in rows {
            let Action::Inspect(inspector::Part::Row(n)) = h.action else {
                unreachable!()
            };
            let (title, lines) = crate::workspace::note_words(&a.view(), h.action).unwrap();
            let name = a.inspector.rows[n].label.trim().to_string();
            assert_eq!(title, name);
            let what = a.row_words(h.action).unwrap().1;
            assert!(!what.is_empty(), "nothing says what {name} is");
            assert_eq!(lines[0], what);
            let row = &a.inspector.rows[n];
            let how = match (a.listed(row.field), row.switch()) {
                (true, _) => "Click lists the choices",
                (_, true) => "Click changes it over",
                _ => "Drag",
            };
            assert!(lines[1].starts_with(how), "{lines:?}");
            // And there is room for it beside the row.
            let (x, y) = middle(h);
            a.motion(x, y);
            look(&mut a, size);
            a.hint_wait_over();
            look(&mut a, size);
            assert_eq!(a.desk.help.hint.shown, Some(h.action), "{name}");
            let n = note(&mut a, size).with_context(|| format!("no note for {name}"))?;
            assert!(!over(&n, &h), "{n:?} lies over {name}, {h:?}");
        }
    }
    Ok(())
}
/// The way of a real key press, with either Shift key and lock keys on.
#[test]
fn the_keys_for_help_arrive_as_the_window_sends_them() -> Result<()> {
    use sdl2::keyboard::{Keycode as K, Mod};
    let mut a = song()?;
    a.load_keys(Some(tempfile::tempdir()?.path().join("keys.json")));
    for shift in [
        Mod::LSHIFTMOD,
        Mod::RSHIFTMOD,
        Mod::LSHIFTMOD | Mod::NUMMOD | Mod::CAPSMOD,
    ] {
        a.key(Chord::of(K::F1, shift), false)?;
        assert!(a.desk.help.panel.is_some(), "{shift:?}");
        a.key(Chord::of(K::F1, shift), false)?;
        assert!(a.desk.help.panel.is_none(), "{shift:?}");
        a.key(Chord::of(K::F8, shift), false)?;
        assert!(!book(&a).keys, "{shift:?}");
        a.key(Chord::of(K::ESCAPE, Mod::NOMOD), false)?;
        a.key(Chord::of(K::Q, shift | Mod::LALTMOD), false)?;
        assert!(book(&a).keys, "{shift:?}");
        a.key(Chord::of(K::ESCAPE, Mod::NOMOD), false)?;
    }
    Ok(())
}
#[test]
fn notes_know_the_value_and_keep_quiet_when_they_should() -> Result<()> {
    let mut a = song()?;
    a.desk.help.live = true;
    let shown = |a: &mut Studio| {
        see(a);
        a.hint_wait_over();
        see(a);
        a.desk.help.hint.shown
    };
    // A knob that no action stands for still has its name.
    a.action(Tab(Page::Devices))?;
    let (name, value) = (a.name_of(Amount(0)), a.value_of(Amount(0)));
    assert_eq!(name.as_deref(), Some("Device 1 Filter • Cutoff"));
    assert!(value.is_some_and(|v| v.ends_with("Hz")));
    // The focus counts as well, for whoever has no pointer.
    a.show_control(Sheet::Session, "Timeline", "Tempo")?;
    keys(&mut a, "Tab Shift+Tab")?;
    let tool = Tool(a.panel.focus.unwrap());
    assert_eq!(shown(&mut a), Some(tool));
    let tempo = a.value_of(tool).unwrap();
    assert!(tempo.contains(&a.now.session.bpm.to_string()), "{tempo}");
    assert!(note(&mut a, SIZES[0]).is_some(), "nothing was drawn");
    // The value has the unit of its scale.
    assert!(a.value_of(Volume(0)).unwrap().contains("dB"));
    // So does a monitor control, and its key stands beside it.
    a.perform(index("go.audio-monitors"))?;
    see(&mut a);
    let at = a.control(Sheet::Wires, "For all", "Dim by");
    let dim = Tool(at.context("no dim")?);
    point(&mut a, dim);
    assert_eq!(shown(&mut a), Some(dim));
    assert_eq!(a.value_of(dim).as_deref(), Some("-20 dB"));
    a.show_control(Sheet::Session, "Timeline", "Tempo")?;
    a.motion(1., 1.);
    // Any key ends it, and it does not hurry back.
    keys(&mut a, "Down")?;
    assert!(a.desk.help.hint.shown.is_none());

    // Never while something is dragged.
    point(&mut a, Volume(0));
    assert_eq!(shown(&mut a), Some(Volume(0)));
    let (x, y) = middle(find(&a, Volume(0)));
    a.press(x, y)?;
    a.motion(x + 6., y);
    assert_eq!(shown(&mut a), None);
    a.release()?;
    // Nor over an open list, the manual or another question.
    for open in ["Ctrl+K", "Shift+F8", "Ctrl+F8"] {
        point(&mut a, Volume(0));
        keys(&mut a, open)?;
        assert_eq!(shown(&mut a), None, "{open}");
        keys(&mut a, "Esc")?;
    }
    // Nor for somebody who does not want them.
    a.hints_toggle()?;
    point(&mut a, Volume(0));
    assert_eq!(shown(&mut a), None);
    assert!(!a.hint_due());
    a.hints_toggle()?;
    point(&mut a, Volume(0));
    assert_eq!(shown(&mut a), Some(Volume(0)));
    // A field full of other things is no control.
    a.action(Tab(Page::Notes))?;
    point(&mut a, Roll(roll::Part::Grid));
    assert_eq!(shown(&mut a), None);
    Ok(())
}

// -------------------------------------------------------------------- tour

/// Every key press as the window gets it, in a window of this size.
fn tap(a: &mut Studio, size: (u32, u32), all: &str) -> Result<()> {
    for k in all.split_whitespace() {
        key(a, &k.replace('_', " "))?;
        look(a, size);
    }
    Ok(())
}
#[test]
fn the_tour_runs_to_its_end_by_keys_and_leaves_an_empty_project_alone() -> Result<()> {
    for size in SIZES {
        let mut a = empty();
        a.desk.help.tour = Some(tour::Tour::offer());
        let before = bytes(&a)?;
        look(&mut a, size);
        for step in 1..tour::count() {
            tap(&mut a, size, "Ctrl+Alt+Space")?;
            let t = a.desk.help.tour.as_ref().context("it ended early")?;
            assert_eq!(t.at, step);
            let id = t.id();
            assert_eq!(t.note, "", "{id}");
            // The card is in the window and not on what it speaks of.
            let card = find(&a, Action::Help(Part::Card));
            assert!(card.x >= 0. && card.x + card.w <= size.0 as f32, "{id}");
            assert!(card.y >= 0. && card.y + card.h <= size.1 as f32, "{id}");
            if let Some(h) = a.tour_target(&a.hits) {
                let small = h.w * h.h < size.0 as f32 * size.1 as f32 * 0.2;
                assert!(!small || !over(&card, &h), "{id} covers {h:?}");
            } else {
                assert_eq!(id, "tour.help", "{id} points at nothing");
            }
            let last = step + 1 == tour::count();
            for (k, must) in [
                (Key::Step(1), true),
                (Key::Step(-1), true),
                (Key::Leave, true),
            ] {
                let h = find(&a, Action::Help(Part::Do(k)));
                assert!(must && h.x + h.w <= card.x + card.w + 0.5, "{id} {last}");
            }
            assert!(bytes(&a)? == before, "{id}");
            assert!(!a.dirty(), "{id}");
        }
        tap(&mut a, size, "Ctrl+Shift+F3")?;
        assert_eq!(a.desk.help.tour.as_ref().unwrap().at, tour::count() - 2);
        tap(&mut a, size, "Ctrl+Alt+Space Ctrl+Alt+Space")?;
        assert!(a.desk.help.tour.is_none() && a.prefs.set.toured);
        assert!(bytes(&a)? == before);
        assert!(!a.dirty() && steps(&a) == 0);
        // It can be left at any step, and started again.
        a.perform(index("help.tour"))?;
        tap(&mut a, size, "Ctrl+Alt+Space Ctrl+Alt+Space Ctrl+Shift+Q")?;
        assert!(a.desk.help.tour.is_none());
    }
    Ok(())
}

/// Doing what the card says moves the tour on, all by keys.
#[test]
fn the_tour_waits_for_the_user_to_do_the_thing() -> Result<()> {
    let mut a = empty();
    let size = SMALL;
    a.desk.help.tour = Some(tour::Tour::offer());
    let to = |a: &mut Studio, id: &str| -> Result<()> {
        for _ in 0..tour::count() {
            if a.desk.help.tour.as_ref().context("over")?.id() == id {
                return Ok(());
            }
            tap(a, size, "Ctrl+Alt+Space")?;
        }
        anyhow::bail!("no step {id}")
    };
    let done = |a: &Studio| a.desk.help.tour.as_ref().is_some_and(|t| t.is_done());
    to(&mut a, "tour.arranger")?;
    assert!(!done(&a) && !a.tour_waits());
    a.arrange.focus = true;
    look(&mut a, size);
    assert!(
        done(&a) && a.tour_waits(),
        "frames are needed until the next step"
    );
    to(&mut a, "tour.track")?;
    assert!(!done(&a));
    // The control has the focus, so one key does it.
    tap(&mut a, size, "Enter")?;
    assert_eq!(a.now.session.tracks.len(), 1);
    assert!(done(&a));
    // The next step comes by itself a moment later.
    a.tour_hurry();
    look(&mut a, size);
    assert_eq!(a.desk.help.tour.as_ref().unwrap().id(), "tour.piano");
    tap(&mut a, size, "Enter")?;
    assert!(done(&a), "{}", a.status);
    to(&mut a, "tour.device")?;
    assert!(!done(&a));
    tap(&mut a, size, "Enter")?;
    assert!(done(&a), "{}", a.status);
    // Whatever the browser has counts, also what is no device of the track.
    to(&mut a, "tour.browser")?;
    look(&mut a, size);
    assert!(!done(&a));
    a.midi_fx("An echo of notes", |c| {
        c.0.push(session::notefx::Device::new(session::notefx::Kind::Echo))
    })?;
    look(&mut a, size);
    assert!(done(&a), "{}", a.status);
    to(&mut a, "tour.palette")?;
    tap(&mut a, size, "Ctrl+K")?;
    assert!(done(&a));
    a.tour_hurry();
    look(&mut a, size);
    assert!(a.desk.palette.is_some(), "an open list is not taken away");
    tap(&mut a, size, "Esc")?;
    assert_eq!(a.desk.help.tour.as_ref().unwrap().id(), "tour.help");
    tap(&mut a, size, "Shift+F1")?;
    assert!(done(&a));
    Ok(())
}

/// The program starts with the list of projects, and the tour goes on from
/// there. What one step has started is not in the way of another.
#[test]
fn the_tour_shows_what_it_speaks_of() -> Result<()> {
    let (mut a, size) = (Studio::new(None)?, SMALL);
    a.open_start()?;
    a.desk.help.tour = Some(tour::Tour::offer());
    look(&mut a, size);
    assert!(a.start_shown());
    let to = |a: &mut Studio, id: &str| -> Result<()> {
        while a.desk.help.tour.as_ref().context("over")?.id() != id {
            tap(a, size, "Ctrl+Alt+Space")?;
        }
        Ok(())
    };
    to(&mut a, "tour.arranger")?;
    assert!(!a.start_shown(), "the song is in sight");
    assert!(a.hits.iter().any(|h| h.action == Action::Seek));
    // Results of the browser are not under the card.
    to(&mut a, "tour.browser")?;
    let (card, field) = (find(&a, Action::Help(Part::Card)), a.tour_target(&a.hits).unwrap());
    assert!(card.x + card.w <= field.x, "{card:?} {field:?}");
    to(&mut a, "tour.mixer")?;
    let (play, _out) = audio::Playback::simulated(&a.now.session, 0, false, session::RATE)?;
    (a.play, a.live.running) = (Some(play), true);
    to(&mut a, "tour.recording")?;
    assert!(!a.live.running, "a recording can begin");
    to(&mut a, "tour.help")?;
    tap(&mut a, size, "Shift+F1")?;
    let t = a.desk.help.tour.as_ref().unwrap();
    assert!(t.is_done() && !a.desk.help.texts.word(t.done_word()).contains("next"));
    Ok(())
}

#[test]
fn the_tour_is_offered_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = Studio::new(None)?;
        a.load_settings(Some(file.clone()));
        a.help_welcome();
        see(&mut a);
        Ok(a)
    };
    let mut a = start()?;
    assert_eq!(a.desk.help.tour.as_ref().context("not offered")?.at, 0);
    // Work goes on behind the offer, and no key is taken from it.
    assert!(a.layers()[0] != Context::Help);
    click(&mut a, Action::Help(Part::Do(Key::Leave)))?;
    assert!(a.desk.help.tour.is_none());
    assert!(start()?.desk.help.tour.is_none(), "it was declined");
    // Whoever has used the program before is not asked.
    fs::write(&file, "{}")?;
    assert!(start()?.desk.help.tour.is_none());
    Ok(())
}

// --------------------------------------------------------------- languages

#[test]
fn another_language_is_read_from_a_folder_and_english_fills_the_gaps() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    fs::write(&file, "{}")?;
    let own = dir.path().join("languages/Zorbic");
    fs::create_dir_all(&own)?;
    fs::write(
        own.join("texts.txt"),
        "area: Zorbs\norder: 50\n\n# words\n= manual: Zorbik\n= normal: Zorm {0}\n\n\
         # device.Gain\ntitle: Zain\nZork zain [device.Limiter|zimiter].\n= Gain: Zor zain.\n\n\
         # tour.welcome\ntitle: Zelkom\nZor zork.\n",
    )?;
    let mut a = Studio::new(None)?;
    a.load_settings(Some(file.clone()));
    see(&mut a);
    assert!(a.desk.help.texts.own.is_none() && a.language_name() == "English");
    let k = a.show_control(Sheet::Settings, "Help", "Language")?;
    a.adjust(k, 1)?;
    assert_eq!(a.language_name(), "Zorbic");
    a.help_open(Place::topic("device.Gain"));
    let article = |a: &Studio| {
        a.desk
            .help
            .panel
            .as_ref()
            .unwrap()
            .reader
            .article
            .clone()
            .unwrap()
    };
    let said = |a: &Studio| format!("{:?}", article(a).pieces);
    assert_eq!(article(&a).title, "Zain");
    assert!(said(&a).contains("Zork zain") && said(&a).contains("Zor zain."));
    // The range is from the table, in the words of the language.
    assert!(
        said(&a).contains("Zorm 0.0 dB") || said(&a).contains("Zorm "),
        "{}",
        said(&a)
    );
    // A setting without a text there has the English one.
    assert!(said(&a).contains("Turns the opposite side down"));
    // So has a topic that is missing.
    a.help_open(Place::topic("device.Limiter"));
    assert_eq!(article(&a).title, "Limiter");
    // It is found by its own words, in the manual and in the files.
    a.desk.help.panel = None;
    keys(&mut a, "Shift+F8")?;
    a.type_text("zain")?;
    assert_eq!(book(&a).reader.place.topic, "device.Gain");
    see(&mut a);
    keys(&mut a, "Esc")?;
    let (txt, _) = export::manual(&a.desk.help.texts, &a.desk.map);
    assert!(txt.starts_with("Zorbik\n") && txt.contains("Zork zain zimiter."));
    // The tour speaks it, too.
    a.perform(index("help.tour"))?;
    see(&mut a);
    let t = a.desk.help.tour.as_ref().unwrap().id();
    assert_eq!(a.desk.help.texts.title(t), "Zelkom");
    // It is kept, for all tabs and for the next start.
    keys(&mut a, "Ctrl+N")?;
    assert!(a.desk.help.texts.own.is_some());
    let mut b = Studio::new(None)?;
    b.load_settings(Some(file.clone()));
    assert_eq!(
        (b.language_name(), b.desk.help.texts.own.is_some()),
        ("Zorbic", true)
    );
    // Gone, it is English, and the program says so.
    fs::remove_dir_all(&own)?;
    let mut b = Studio::new(None)?;
    b.load_settings(Some(file));
    assert!(
        b.desk.help.texts.own.is_none() && b.status.contains("Zorbic"),
        "{}",
        b.status
    );
    b.help_open(Place::topic("device.Gain"));
    assert_eq!(article(&b).title, "Gain");
    Ok(())
}

// ------------------------------------------------------- the rest of the work

/// Reading leaves projects of every earlier stage as they are, to the byte.
#[test]
fn old_projects_stay_the_same_while_somebody_reads() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (name, bytes) in audio::stage_tests::files()? {
        let path = dir.path().join(format!("{name}.tcs"));
        fs::write(&path, &bytes)?;
        let mut a = Studio::new(None)?;
        a.desk.help.live = true;
        a.open_project(&path)?;
        see(&mut a);
        keys(
            &mut a,
            "Shift+F1 Tab Enter Alt+Left Alt+Enter F6 F7 Shift+F1 Esc Shift+F8",
        )?;
        see(&mut a);
        a.type_text("tempo")?;
        keys(&mut a, "Ctrl+Enter")?;
        a.perform(index("help.tour"))?;
        for _ in 0..tour::count() {
            keys(&mut a, "Ctrl+Alt+Space")?;
            see(&mut a);
        }
        assert!(!a.dirty(), "{name}");
        keys(&mut a, "Ctrl+S")?;
        let limit = Instant::now() + std::time::Duration::from_secs(60);
        while a.job.is_some() {
            a.tick()?;
            assert!(Instant::now() < limit);
        }
        assert!(fs::read(&path)? == bytes, "{name} was saved differently");
    }
    Ok(())
}

#[test]
fn drawing_stays_quick_with_the_help_open() -> Result<()> {
    let mut a = wide(256)?;
    a.desk.help.live = true;
    let fonts = fonts();
    let frame = |a: &mut Studio| -> Result<f64> {
        let mut recorder = skia_safe::PictureRecorder::new();
        let canvas = recorder.begin_recording(skia_safe::Rect::from_wh(1920., 1080.), false);
        let t = crate::audio::pace::Watch::start();
        a.tick()?;
        a.refresh_tools(1080.);
        let mut hits = vec![];
        let mut d = crate::paint::Draw {
            canvas,
            fonts: &fonts,
            hits: &mut hits,
            sx: 1.,
            sy: 1.,
        };
        crate::workspace::draw(&mut d, &a.view(), 1920., 1080.);
        a.hits = hits;
        Ok(t.elapsed().as_secs_f64() * 1000.)
    };
    let limit = if cfg!(debug_assertions) { 160. } else { 16. };
    let check = |a: &mut Studio, what: &str| -> Result<()> {
        frame(a)?;
        let mut least = f64::MAX;
        for _ in 0..12 {
            least = least.min(frame(a)?);
        }
        println!("{what}: {least:.1} ms of commands");
        assert!(least < limit, "{what} took {least:.1} ms");
        Ok(())
    };
    check(&mut a, "without help")?;
    // The longest text there is, following the focus.
    a.help_open(Place::topic("instrument.Polysynth"));
    a.desk.help.panel.as_mut().unwrap().pinned = true;
    check(&mut a, "with the panel")?;
    a.help_manual(false)?;
    check(&mut a, "with the manual")?;
    a.help_manual(true)?;
    check(&mut a, "with the key reference")?;
    Ok(())
}
