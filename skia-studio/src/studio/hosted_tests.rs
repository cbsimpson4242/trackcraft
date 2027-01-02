// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages of hosted plug-ins, worked like a user does, with the synthetic
//! plug-ins and a simulated output.
use super::*;
use crate::{
    audio::{
        plugins::{studio_tests::studio as plugin, tests::setup},
        simulated::Output as Speakers,
        Playback,
    },
    paint, workspace,
};
use skia_safe::surfaces;

pub(in crate::studio) fn draw(a: &mut Studio, w: f32, h: f32) -> Result<()> {
    a.tick()?;
    a.refresh_tools(h);
    let mut surface = surfaces::raster_n32_premul((w as i32, h as i32)).unwrap();
    let mut hits = vec![];
    workspace::draw(
        &mut paint::Draw {
            canvas: surface.canvas(),
            fonts: &paint::Fonts::new()?,
            hits: &mut hits,
            sx: 1.,
            sy: 1.,
        },
        &a.view(),
        w,
        h,
    );
    a.hits = hits;
    Ok(())
}
pub(in crate::studio) fn press(a: &mut Studio, key: &str) -> Result<()> {
    let chord = keymap::Chord::parse(key).context("no such key")?;
    let held = |m| chord.mods & m != 0;
    a.modifiers(held(keymap::SHIFT), held(keymap::CTRL), held(keymap::ALT));
    let done = a.key(chord, false);
    a.modifiers(false, false, false);
    a.refresh_tools(900.);
    done
}
/// A project with one audio track that holds these effects.
pub(in crate::studio) fn project(names: &[&str]) -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks.truncate(2);
    for t in &mut a.now.session.tracks {
        t.lane.chain.clear();
        t.lane.sound = Default::default();
    }
    for name in names {
        hosted::insert(&mut a.now.session, Owner::Track(0), plugin(name), None)?;
    }
    a.now.session.settle_plugins();
    a.now.track = 0;
    a.open_plugins()?;
    a.refresh_tools(900.);
    Ok(a)
}
pub(in crate::studio) fn play(a: &mut Studio) -> Result<Speakers> {
    (a.looping, a.cursor) = (false, 0);
    let (p, out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.play = Some(p);
    a.live.base = Some(a.now.session.clone());
    Ok(out)
}
pub(in crate::studio) fn value(a: &Studio, label: &str) -> String {
    let mut all = a.panel.tools.iter();
    let found = all.find(|t| t.label == label);
    found
        .unwrap_or_else(|| panic!("no control {label}"))
        .value
        .clone()
}
/// Use the control with this label, as a click does.
pub(in crate::studio) fn click(a: &mut Studio, label: &str, d: i32) -> Result<()> {
    let mut all = a.panel.tools.iter();
    let k = all.position(|t| t.label == label);
    let k = k.unwrap_or_else(|| panic!("no control {label}"));
    a.adjust(k, d)?;
    a.refresh_tools(900.);
    Ok(())
}
/// Tick, with a little sound now and then, until something is so.
pub(in crate::studio) fn until(
    a: &mut Studio,
    out: &mut Option<&mut Speakers>,
    what: &str,
    done: impl Fn(&Studio) -> bool,
) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(a) {
        assert!(
            Instant::now() < end,
            "never came: {what}; {}; {:?}; {:?} {:?} held {:?} writing {}",
            a.status,
            a.hosted
                .kept
                .iter()
                .map(|k| k.of.status())
                .collect::<Vec<_>>(),
            a.hosted.due,
            a.hosted.asked,
            a.hosted.held,
            a.envelope_writing()
        );
        if let Some(out) = out {
            out.play(512, Instant::now());
        }
        a.tick()?;
        a.refresh_tools(900.);
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}
pub(in crate::studio) fn param(a: &Studio, spot: usize, id: u32) -> f64 {
    let s = &a.now.session;
    let (_, _, p) = s.seats()[spot];
    p.params().iter().find(|p| p.id == id).unwrap().value
}
pub(in crate::studio) fn uid(a: &Studio, spot: usize) -> u64 {
    a.now.session.seats()[spot].2.uid()
}

#[test]
fn every_page_draws_and_answers_to_keys_and_clicks() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["many", "late"])?;
    let mut seen = std::collections::HashSet::new();
    for (w, h) in [(1440., 900.), (1160., 740.)] {
        for page in PAGES {
            draw(&mut a, w, h)?;
            assert_eq!(value(&a, "Page"), page);
            for k in 0..a.panel.tools.len() {
                let hit = a.hits.iter().find(|h| h.action == Action::Tool(k));
                let hit = hit.unwrap_or_else(|| panic!("{page}: control {k} is not drawn"));
                assert!(
                    hit.h >= 18. && hit.x >= 0. && hit.x + hit.w <= w,
                    "{page} {k}"
                );
                let t = &a.panel.tools[k];
                let row = controls::find(controls::Sheet::Hosted, t.group, &t.label);
                let row = row.unwrap_or_else(|| panic!("{}: {} is not listed", t.group, t.label));
                seen.insert(row.id());
            }
            click(&mut a, "Page", 1)?;
        }
    }
    // Their cards in the row of devices, at rest and while they run.
    a.action(Action::Tab(Tab::Devices))?;
    draw(&mut a, 1440., 900.)?;
    let opens = Action::Device(sound::device::Part::Open(1));
    let hit = *a
        .hits
        .iter()
        .find(|h| h.action == opens)
        .context("no card")?;
    a.press(hit.x + hit.w / 2., hit.y + hit.h / 2.)?;
    a.release()?;
    assert!(a.hosted_open());
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Device"), "Late, one of 2");
    click(&mut a, "Device", 1)?;
    // From device to device, and through banks of parameters.
    assert_eq!(value(&a, "Device"), "Many, one of 2");
    click(&mut a, "Device", 1)?;
    assert_eq!(value(&a, "Device"), "Late, one of 2");
    assert_eq!(value(&a, "Latency"), "100 frames, 2.1 ms");
    click(&mut a, "Device", -1)?;
    click(&mut a, "Page", 1)?;
    assert_eq!(value(&a, "Bank"), "1 of 250");
    click(&mut a, "Bank", -1)?;
    assert_eq!(
        (value(&a, "Bank"), a.panel.tools.len()),
        ("250 of 250".into(), 12)
    );
    // The keyboard does all that the pointer can.
    a.panel.focus = None;
    for _ in 0..12 {
        press(&mut a, "Tab")?;
    }
    assert_eq!(a.panel.focus, Some(11));
    press(&mut a, "Enter")?;
    press(&mut a, "Enter")?;
    press(&mut a, "Shift+Enter")?;
    let knob = a.panel.tools[11].label.clone();
    assert_eq!(knob, "Knob 1999");
    assert!((param(&a, 0, 2999) - 0.02).abs() < 1e-6);
    let focus = a.focused_parameter().context("no parameter")?;
    assert!(matches!(
        focus,
        (Owner::Track(0), Param::Hosted { id: 2999, .. })
    ));
    // One step of undo for each parameter that was moved.
    a.action(Action::Undo)?;
    assert_eq!(param(&a, 0, 2999), 0.);
    // Without a plug-in there is still the way to one.
    let mut b = project(&[])?;
    draw(&mut b, 1160., 740.)?;
    assert_eq!(value(&b, "Device"), "None");
    assert!(b.panel.tools.iter().any(|t| t.label == "Add plug-in"));
    seen.insert("plugin-page.plug-in.add-plug-in".into());
    let rows = controls::all().filter(|c| c.sheet == controls::Sheet::Hosted);
    for c in rows {
        assert!(seen.contains(&c.id()), "{} is on no page", c.id());
    }
    Ok(())
}

#[test]
fn a_knob_turned_in_the_plugin_is_in_the_project_at_once() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["hand"])?;
    let mut out = play(&mut a)?;
    let i = live::find(uid(&a, 0)).context("not running")?;
    a.tick()?;
    let before = a.now.id;
    i.set(1000, 1.);
    until(&mut a, &mut Some(&mut out), "the last value", |a| {
        param(a, 0, 1001) == 5.9
    })?;
    assert!(a.status.starts_with("Hand • Knob"), "{}", a.status);
    // The remote page and the inspector show the same.
    a.inspect_refresh();
    let row = a.inspector.rows.iter().find(|r| r.label == "Knob");
    // The first one is the mix that every device of the rack has.
    let shown = a.remote(2).context("no remote control")?;
    assert_eq!(shown.name, "Knob");
    assert!((shown.value - 0.59).abs() < 1e-6, "{shown:?}");
    assert!(row.is_some_and(|r| !r.value.is_empty()));
    // At rest it becomes one step that undo takes back, there as well.
    until(&mut a, &mut Some(&mut out), "a step", |a| {
        a.now.id != before
    })?;
    assert_eq!(a.undo.labels().last(), Some("Hand settings"));
    let (seat, _, p) = a.now.session.seats()[0];
    assert!(p.params().iter().all(|p| p.value == p.base));
    // It can be learned, though nothing here was touched.
    let touched = a.hosted_touched().context("nothing was touched")?;
    assert_eq!(touched, (seat.owner, address(seat, p, 1001)));
    a.hosted.page = 1;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Last touched"), "Knob");
    a.action(Action::Undo)?;
    assert_eq!(param(&a, 0, 1001), 1.);
    until(&mut a, &mut Some(&mut out), "the old value", |a| {
        i.values().get(&1001) == Some(&1.) && param(a, 0, 1001) == 1.
    })?;
    assert!(!a.play.as_ref().unwrap().done());
    Ok(())
}

#[test]
fn a_pass_writes_what_the_plugin_does_until_it_lets_go() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["hand"])?;
    let mut out = play(&mut a)?;
    let (seat, _, p) = a.now.session.seats()[0];
    let (seat, p) = (seat, p.clone());
    let p = &p;
    let knob = address(seat, p, 1001);
    a.envelope.mode = 1;
    for _ in 0..20 {
        out.play(512, Instant::now());
        a.tick()?;
    }
    // Its own hand starts to turn the other knob.
    a.now.session.plugin_mut(seat).unwrap().set(1000, 1.)?;
    let now = a.now.session.plugin(seat).unwrap();
    live::find(p.uid()).context("not running")?.follow(now);
    until(&mut a, &mut Some(&mut out), "a curve", |a| {
        auto::points(&a.now.session, seat.owner, &knob).is_some_and(|p| p.len() > 2)
    })?;
    until(&mut a, &mut Some(&mut out), "its end", |a| {
        a.hosted.held.is_empty() && !a.envelope_writing()
    })?;
    let curve = auto::points(&a.now.session, seat.owner, &knob).unwrap();
    let top = curve.iter().map(|p| p.value).fold(0., f32::max);
    assert!((top - 0.59).abs() < 0.011, "{top}");
    // The hand let go, so what comes later is as it was.
    let last = curve.last().unwrap();
    assert!((last.value - 0.1).abs() < 1e-3, "{curve:?}");
    assert_eq!(param(&a, 0, 1001), 1.);
    Ok(())
}

#[test]
fn a_plugin_that_dies_says_so_and_comes_back() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["break", "late"])?;
    let mut out = play(&mut a)?;
    let bad = uid(&a, 0);
    live::find(bad).context("not running")?.set(1000, 1.);
    until(&mut a, &mut Some(&mut out), "the news", |a| {
        value(a, "Health").contains("crashed")
    })?;
    assert!(
        a.status.contains("Break stopped") && a.status.contains("Reload"),
        "{}",
        a.status
    );
    assert!(!a.play.as_ref().unwrap().done());
    press(&mut a, "Ctrl+Alt+Shift+W")?;
    until(&mut a, &mut Some(&mut out), "a new one", |a| {
        value(a, "Health") == "Running"
    })?;
    let i = live::find(bad).context("not there")?;
    assert_eq!(i.status(), Status::Running);
    until(&mut a, &mut Some(&mut out), "some work", |a| {
        value(a, "Processor") != "0.0%"
    })?;
    Ok(())
}

#[test]
fn presets_are_stepped_through_saved_and_loaded() -> Result<()> {
    let dir = setup();
    let mut a = project(&["presets"])?;
    press(&mut a, "Ctrl+Alt+.")?;
    until(&mut a, &mut None, "the list", |a| {
        value(a, "Preset") == "2 to choose from"
    })?;
    for (key, name, level) in [
        ("Ctrl+Alt+.", "Soft", 0.5),
        ("Ctrl+Alt+.", "Loud", 3.),
        ("Ctrl+Alt+,", "Soft", 0.5),
    ] {
        press(&mut a, key)?;
        assert_eq!(value(&a, "Preset"), name);
        until(&mut a, &mut None, name, |a| param(a, 0, 1000) == level)?;
    }
    assert!(!a.undo.is_empty());
    // A file of the plug-in's own, chosen from the list of files.
    let file = dir.path().join("Mine.level");
    std::fs::write(&file, "level 1.5")?;
    a.hosted.wanted = Some(uid(&a, 0));
    a.browse(dir.path().to_path_buf())?;
    assert!(a.hosted_wants(&file));
    a.drop_file(&file)?;
    assert!(a.hosted_open() && a.panel.browser.is_none());
    until(&mut a, &mut None, "the file", |a| param(a, 0, 1000) == 1.5)?;
    // Sounds still go to a track of their own.
    assert!(!a.plugin_preset_file(Path::new("/nowhere/kick.wav"))?);
    Ok(())
}

#[test]
fn connections_are_made_from_the_page() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["listen"])?;
    // The pages go round both ways.
    click(&mut a, "Page", -1)?;
    assert_eq!(value(&a, "Page"), PAGES[PAGES.len() - 1]);
    while value(&a, "Page") != "Connections" {
        click(&mut a, "Page", -1)?;
    }
    assert_eq!(value(&a, "Listens to"), "Nothing");
    // A click opens the list of everything, and a right click goes back one.
    click(&mut a, "Listens to", 1)?;
    assert_eq!(a.desk.palette.as_ref().unwrap().scope, crate::studio::lists::Scope::Sources);
    let first = a.now.session.tracks[1].lane.name.clone();
    a.type_text(&first)?;
    press(&mut a, "Enter")?;
    a.refresh_tools(900.);
    let other = a.now.session.tracks[1].lane.name.clone();
    assert_eq!(value(&a, "Listens to"), other);
    click(&mut a, "Taken", 1)?;
    assert_eq!(value(&a, "Taken"), "Before fader");
    // A bus that this track feeds cannot be heard by it.
    let id = a.now.session.routing.add("Group")?;
    a.now.session.tracks[0].lane.routing.output = audio::routing::Output::Bus(id);
    click(&mut a, "Listens to", -1)?;
    assert_eq!(value(&a, "Listens to"), "Nothing");
    click(&mut a, "Listens to", -1)?;
    assert_ne!(value(&a, "Listens to"), "Group");
    assert!(a.status.contains("Group would feed back"), "{}", a.status);

    // Effects on everything go to a bus in front of the master.
    press(&mut a, "Ctrl+Alt+U")?;
    let main = a.now.session.routing.main;
    assert!(main != 0 && a.sound_owner() == Owner::Bus(main));
    let owner = a.plugin_goal(0);
    assert_eq!(owner, Owner::Track(0));
    a.hosted.adding = Some((Owner::Bus(main), None));
    assert_eq!(a.plugin_goal(0), Owner::Bus(main));
    a.plugin_place(Owner::Bus(main), plugin("wide"), false)?;
    a.plugin_place(Owner::Bus(main), plugin("mono"), true)?;
    let effects = &a.now.session.routing.bus(main).unwrap().effects;
    assert_eq!(
        (effects.len(), effects.module(0).unwrap().title()),
        (1, "Mono".into())
    );
    assert!(a
        .plugin_place(Owner::Bus(main), plugin("multi"), false)
        .is_err());
    // The mixer lists it, and opens its page.
    a.mixer_refresh();
    let strip = a.mixer.strips.iter().find(|s| s.name == "Mix").unwrap();
    assert_eq!(strip.inserts[0].name, "Mono");
    Ok(())
}

#[test]
fn instruments_get_tracks_controllers_and_recordings() -> Result<()> {
    let _dir = setup();
    let mut a = project(&[])?;
    a.now.session.tracks[0] = session::synth(120, vec![(4, 40, 100)], session::Voice::Sine, 0)?;
    let owner = Owner::Track(0);
    for name in ["octave", "multi"] {
        a.plugin_place(owner, plugin(name), false)?;
    }
    a.open_plugins()?;
    a.refresh_tools(900.);
    press(&mut a, "Ctrl+Alt+T")?;
    assert_eq!(a.now.session.tracks.len(), 5);
    assert_eq!(a.now.session.outs_of(0), 3);
    a.now.track = 0;
    // The note effect comes first, the instrument behind it.
    assert_eq!(value(&a, "Device"), "Multi, one of 2");
    a.hosted.page = 2;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Further outputs"), "3 of 3 in use");
    click(&mut a, "Send it", 1)?;
    click(&mut a, "Resting value", 1)?;
    let l = &a.now.session.tracks[0].lane;
    assert_eq!(l.plugin.as_ref().unwrap().controls, [(1, 1)]);
    // Note down what the note effect makes, and find it on a new track.
    let mut out = play(&mut a)?;
    press(&mut a, "Ctrl+Alt+K")?;
    until(&mut a, &mut Some(&mut out), "notes", |a| {
        let c = a.hosted.capture.as_ref();
        c.is_some_and(|c| c.sent.iter().filter(|m| m.data[0] >> 4 >= 8).count() >= 3)
    })?;
    a.play = None;
    a.tick()?;
    let s = &a.now.session;
    assert!(s.tracks[0].lane.mute, "{}", a.status);
    let new = &s.tracks[1].lane;
    let notes = &new.sequence.as_ref().context("no notes")?.notes;
    assert_eq!((notes[0].key, notes[0].velocity), (52, 100));
    assert_eq!(notes[0].tick, session::BAR / 4);
    assert!(new.players.is_empty() && new.plugin.is_some());
    // The controller that came with them is there with its curve.
    let wheel = auto::points(s, Owner::Track(1), &Param::Control(1));
    assert!(wheel.is_some_and(|p| (p[0].value - 100. / 127.).abs() < 1e-3));
    Ok(())
}

#[test]
fn a_plugin_starts_a_stack_of_its_voices() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["listen"])?;
    // Only an instrument has notes to stack.
    a.hosted.page = 2;
    a.refresh_tools(900.);
    for label in ["Stacked voices", "Most voices", "Moved per note"] {
        assert_eq!(value(&a, label), "—");
    }
    assert!(click(&mut a, "Stacked voices", 1).is_err());

    a.now.session.tracks[0] = session::synth(120, vec![(4, 40, 100)], session::Voice::Sine, 0)?;
    a.plugin_place(Owner::Track(0), plugin("choir"), false)?;
    a.open_plugins()?;
    a.hosted.page = 2;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Stacked voices"), "1");
    assert_eq!(value(&a, "Most voices"), "32 notes x 1");
    assert_eq!(value(&a, "Moved per note"), "2 settings");
    click(&mut a, "Stacked voices", 1)?;
    click(&mut a, "Stacked voices", 1)?;
    assert_eq!(value(&a, "Stacked voices"), "3");
    assert_eq!(value(&a, "Most voices"), "10 notes x 3");
    let stack = |a: &Studio| a.now.session.tracks[0].lane.plugin.as_ref().unwrap().stack;
    assert_eq!(stack(&a), 3);
    for _ in 0..20 {
        click(&mut a, "Stacked voices", 1)?;
    }
    assert_eq!(
        (stack(&a), value(&a, "Most voices")),
        (16, "2 notes x 16".into())
    );
    for _ in 0..20 {
        click(&mut a, "Stacked voices", -1)?;
    }
    assert_eq!(
        (stack(&a), value(&a, "Most voices")),
        (0, "32 notes x 1".into())
    );
    click(&mut a, "Most voices", 1)?;
    assert!(a.status.contains("32 voices"), "{}", a.status);
    click(&mut a, "Moved per note", 1)?;
    assert!(
        a.status.starts_with("Modulators move these"),
        "{}",
        a.status
    );

    // The keyed one knows notes by their key alone, so none can be stacked.
    a.plugin_place(Owner::Track(0), plugin("keyed"), false)?;
    a.open_plugins()?;
    a.hosted.page = 2;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Stacked voices"), "—");
    assert_eq!(value(&a, "Moved per note"), "1 setting");
    assert!(click(&mut a, "Stacked voices", 1).is_err());
    Ok(())
}

#[test]
fn a_save_takes_along_what_plugins_have_not_told_yet() -> Result<()> {
    let dir = setup();
    let mut a = project(&["big"])?;
    let state = a.now.session.seats()[0].2.state().clone();
    a.hosted_instance(uid(&a, 0))?;
    let (seat, _, p) = a.now.session.seats()[0];
    let knob = address(seat, p, 1000);
    a.param_moved(seat.owner, knob, 0.25)?;
    assert_eq!(*a.now.session.seats()[0].2.state(), state);
    let i = live::find(uid(&a, 0)).unwrap();
    assert!(i.ready(Instant::now() + Duration::from_secs(20)));
    a.hosted_flush();
    let p = a.now.session.seats()[0].2;
    assert!(*p.state() != state && p.params()[0].base == 50.);
    let path = dir.path().join("flushed.tcs");
    a.now.session.save(&path, false)?;
    assert_eq!(Session::open(&path)?.seats()[0].2, p);
    // Another project on show lets go of the processes of this one.
    drop(i);
    a.hosted_rest();
    assert!(live::find(uid(&a, 0)).is_none());
    Ok(())
}

#[test]
fn a_new_latency_is_followed_without_anyone_asking() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["late"])?;
    let mut out = play(&mut a)?;
    let (seat, _, p) = a.now.session.seats()[0];
    let knob = address(seat, p, 1000);
    a.param_moved(seat.owner, knob, 0.5)?;
    until(&mut a, &mut Some(&mut out), "the latency", |a| {
        value(a, "Latency").starts_with("2048 frames")
    })?;
    assert_eq!(a.now.session.tracks[0].lane.sound.latency(), 2048);
    assert!(!a.play.as_ref().unwrap().done());
    Ok(())
}

/// The whole song, as an export has it.
fn rendered(s: &Session) -> Result<Vec<f32>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("mix.wav");
    audio::export(s, &path)?;
    let wav = hound::WavReader::open(&path)?.into_samples::<f32>();
    Ok(wav.collect::<hound::Result<_>>()?)
}
/// The insert of an older project can join the other devices, curves and all.
#[test]
fn an_old_insert_moves_into_the_chain() -> Result<()> {
    let _dir = setup();
    let mut a = project(&[])?;
    let old = plugin("wide");
    let param = Param::Plugin {
        plugin: old.id().into(),
        id: 1000,
    };
    let owner = Owner::Track(0);
    a.now.session.tracks[0].lane.plugin = Some(old);
    a.now.session.settle_plugins();
    let points = vec![auto::Point::new(0, 0.5, auto::Shape::Hold)];
    auto::store(&mut a.now.session, owner, &param, points.clone())?;
    let before = rendered(&a.now.session)?;
    a.open_plugins()?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Move"), "Into the chain");
    click(&mut a, "Move", 1)?;
    let l = &a.now.session.tracks[0].lane;
    assert!(l.plugin.is_none() && l.sound.len() == 1);
    let curves = auto::curves(&a.now.session, owner);
    assert!(matches!(curves[0].param, Param::Hosted { id: 1000, .. }));
    assert_eq!(curves[0].points, points);
    let after = rendered(&a.now.session)?;
    assert_eq!(before.len(), after.len());
    let far = before.iter().zip(&after).map(|(x, y)| (x - y).abs());
    assert!(far.fold(0., f32::max) < 1e-6);
    // Copied to another track, it is an instance of its own.
    a.copy_devices()?;
    a.now.track = 1;
    a.pick_tracks(vec![1]);
    a.paste_copied_devices()?;
    let all: Vec<u64> = a.now.session.seats().iter().map(|x| x.2.uid()).collect();
    assert!(all.len() == 2 && all[0] != all[1]);
    Ok(())
}

/// What plays a track is the plug-in and not the synth that the notes had
/// before, and all places that name it say so.
#[test]
fn a_plugin_that_plays_a_track_is_named_wherever_the_track_is() -> Result<()> {
    use crate::paint::audit;
    let _dir = setup();
    let mut a = project(&[])?;
    a.now.session.tracks.truncate(1);
    a.now.session.tracks[0] = session::synth(120, vec![(4, 40, 100)], session::Voice::Sine, 0)?;
    a.now.session.tracks[0].lane.name = "Lead".into();
    let words = |a: &mut Studio| -> Result<[Vec<String>; 2]> {
        let mut all = vec![];
        for page in ["go.notes", "go.clip"] {
            a.perform(commands::index(page))?;
            draw(a, 1440., 900.)?;
            audit::begin();
            draw(a, 1440., 900.)?;
            all.extend(audit::end().into_iter().map(|t| t.0));
        }
        let with = |w: &str| {
            let fits = |t: &&String| t.to_lowercase().contains(w);
            all.iter().filter(fits).cloned().collect()
        };
        Ok([with("synth"), with("multi")])
    };
    let [synth, _] = words(&mut a)?;
    assert!(synth.len() >= 4, "{synth:?}");
    a.plugin_place(Owner::Track(0), plugin("multi"), false)?;
    let [synth, multi] = words(&mut a)?;
    assert!(synth.is_empty(), "{synth:?}");
    assert!(multi.len() >= 4, "{multi:?}");
    Ok(())
}

/// Every text of the plug-in pages, and of the modulators below them, can be
/// read in every theme.
#[test]
fn plugin_pages_are_readable_in_every_theme() -> Result<()> {
    use crate::{paint::audit, theme::Theme};
    let _dir = setup();
    let mut a = project(&["many", "listen", "late"])?;
    a.now.session.tracks[1] = session::synth(120, vec![(4, 40, 100)], session::Voice::Sine, 0)?;
    for name in ["octave", "multi"] {
        a.plugin_place(Owner::Track(1), plugin(name), false)?;
    }
    a.now.session.spread_outputs(1)?;
    a.arrange_refresh();
    let mut poor = vec![];
    let mut count = 0;
    for theme in Theme::ALL {
        a.dress(theme, 0);
        let need = if theme == Theme::HighContrast {
            7.
        } else {
            4.5
        };
        for track in 0..2 {
            a.now.track = track;
            a.open_plugins()?;
            press(&mut a, "Shift+U")?;
            assert!(!a.sway_chips().is_empty());
            for (page, name) in PAGES.iter().enumerate() {
                a.hosted.page = page;
                draw(&mut a, 1440., 900.)?;
                audit::begin();
                draw(&mut a, 1440., 900.)?;
                for (text, color, r) in audit::end() {
                    count += 1;
                    if color != crate::theme::FAINT && r < need {
                        poor.push(format!("{r:.2} {theme:?} {name}: {text}"));
                    }
                }
            }
        }
    }
    a.dress(Theme::Dark, 0);
    draw(&mut a, 1440., 900.)?;
    assert!(count > 1_000 && poor.is_empty(), "{count}: {poor:#?}");
    Ok(())
}

/// A project of another computer names plug-ins that nobody has approved here.
/// They wait with their settings, nothing of them runs, and one approval gets
/// all of them going that were on.
#[test]
fn plugins_of_an_imported_project_wait_until_their_file_is_approved() -> Result<()> {
    let dir = setup();
    let mut a = project(&["late", "wide"])?;
    let late = a.now.session.seats()[0].0;
    a.now.session.plugin_mut(late).unwrap().set(1000, 321.)?;
    let off = a.now.session.seats()[1].0;
    a.now.session.power_plugin(off, false)?;
    let m = crate::audio::modulation::Modulator::new(
        crate::audio::modulation::Kind::Lfo,
        a.hosted_home().context("no home")?,
    );
    crate::audio::modulation::all_mut(&mut a.now.session, Owner::Track(0))
        .context("no place")?
        .add(m)?;
    let path = dir.path().join("Theirs.dawproject");
    session::interchange::write_dawproject(
        &a.now.session,
        "Theirs",
        &path,
        &Default::default(),
        &mut Default::default(),
    )?;
    // Another computer, where nothing was approved so far.
    let here = tempfile::tempdir()?;
    plugins::use_config(here.path());
    let read = session::interchange::open(&path, &Default::default())?;
    assert!(read.report.to_string().contains("bypassed until"));
    let mut b = Studio::from_session(read.session, "Theirs".into());
    b.now.track = 0;
    b.open_plugins()?;
    b.refresh_tools(900.);
    let on = |a: &Studio| {
        a.now
            .session
            .seats()
            .iter()
            .map(|x| x.1)
            .collect::<Vec<_>>()
    };
    assert_eq!(on(&b), [false, false]);
    assert_eq!(value(&b, "Health"), "Not approved here");
    assert_eq!(b.sway_chips().len(), 1);
    // Neither playing nor any control of the page starts it.
    let mut out = play(&mut b)?;
    for _ in 0..20 {
        out.play(512, Instant::now());
        b.tick()?;
    }
    for (k, tool) in ["Power", "Own window", "Reload"].into_iter().enumerate() {
        let done = click(&mut b, tool, 1);
        assert!(done.is_err() || k == 0, "{tool}: {}", b.status);
        b.tick()?;
    }
    b.play = None;
    let seats = b.now.session.seats();
    let file = seats[0].2.path().to_path_buf();
    assert!(seats.iter().all(|x| live::find(x.2.uid()).is_none_or(|i| {
        i.ready(Instant::now() + Duration::from_secs(5));
        matches!(i.status(), Status::Failed(_))
    })));
    b.action(Undo)?;
    // One approval of the file, by the user.
    b.plugin_waits();
    let list = Plugin::approve_all(&file)?;
    assert!(b.plugin_waited(&list)?);
    assert_eq!(on(&b), [true, false], "{}", b.status);
    let seat = b.now.session.seats()[0].0;
    let p = b.now.session.plugin(seat).context("gone")?;
    assert!(p.approved() && !p.held);
    assert_eq!(
        p.params().iter().find(|p| p.id == 1000).unwrap().value,
        321.
    );
    let id = p.uid();
    until(&mut b, &mut None, "the plug-in", |_| {
        live::find(id).is_some_and(|i| i.status() == Status::Running)
    })?;
    Ok(())
}

/// A plug-in may take its time with 64 MiB of settings. The window goes on
/// meanwhile, and the file has them all.
#[test]
fn saving_a_large_state_never_holds_the_window_up() -> Result<()> {
    let dir = setup();
    let file = crate::audio::plugins::tests::compile_with(
        dir.path(),
        "studio_clap.c",
        "Huge.clap",
        "-DBIG_STATE=(64u<<20)",
    );
    let huge = Plugin::approve_all(&file)?
        .into_iter()
        .find(|p| p.id().ends_with(".big"))
        .context("no such plug-in")?;
    let mut a = project(&[])?;
    hosted::insert(&mut a.now.session, Owner::Track(0), huge, None)?;
    a.now.session.settle_plugins();
    a.open_plugins()?;
    a.shelf.root = Some(dir.path().into());
    let id = uid(&a, 0);
    a.hosted_instance(id)?;
    let i = live::find(id).context("not loaded")?;
    assert!(i.ready(Instant::now() + Duration::from_secs(60)));
    let (seat, _, p) = a.now.session.seats()[0];
    let knob = address(seat, p, 1000);
    a.param_moved(seat.owner, knob, 0.25)?;
    let path = dir.path().join("Huge.tcs");
    let began = Instant::now();
    a.save_named(path.to_str().context("name")?)?;
    let asked = began.elapsed();
    assert!(a.writes() && a.job.is_none(), "it waited for the plug-in");
    let mut longest = Duration::ZERO;
    while a.writes() {
        assert!(began.elapsed() < Duration::from_secs(120), "{}", a.status);
        let one = crate::audio::pace::Watch::start();
        a.tick()?;
        longest = longest.max(one.elapsed());
        std::thread::sleep(Duration::from_millis(2));
    }
    println!(
        "64 MiB of settings: saved after {:?}, asked for in {asked:?}, longest turn {longest:?}",
        began.elapsed()
    );
    assert!(!a.dirty(), "{}", a.status);
    let read = Session::open(&path)?;
    let p = read.seats()[0].2;
    assert!(p.state().bytes()?.len() > 64 << 20);
    assert_eq!((p.params()[0].value, p.params()[0].base), (50., 50.));
    assert!(longest < began.elapsed() / 2, "{longest:?}");
    Ok(())
}

/// Plug-ins go to any place in the tree, and are worked there like on a track.
#[test]
fn plugins_sit_in_the_chains_of_containers() -> Result<()> {
    let _dir = setup();
    let mut a = project(&[])?;
    a.now.session.tracks[0] = session::synth(120, vec![(4, 40, 100)], session::Voice::Sine, 0)?;
    let seq = a.now.session.tracks[0].sequence()?;
    a.now.session.reinstrument(0, seq, vec![])?;
    let owner = Owner::Track(0);
    let clean = a.now.session.tracks[0].lane.clone();
    let id = a.now.session.tracks[0].enclose(session::rig::Kind::Layers)?;
    a.now.session.tracks[0].add_cell(Way::default(), None, session::Lane::cell("B".into()))?;
    let cell = Way::default().then(id);
    let place = |a: &mut Studio, way, item, to, name: &str| -> Result<()> {
        a.hosted.within = Some(Within {
            track: 0,
            way,
            item,
            to,
            seat: None,
        });
        assert_eq!(a.plugin_goal(1), Owner::Track(0));
        a.plugin_place(owner, plugin(name), false)
    };
    let lane = |a: &Studio, way: Way| {
        let l = a.now.session.tracks[0].lane.within(way.path());
        l.unwrap().clone()
    };
    // Effects behind each other in a layer, and one in a container there.
    let top = Way::default();
    place(&mut a, top, Item::Cell(id), Where::Inside, "wide")?;
    let first = lane(&a, cell).sound.modules[0].id;
    place(&mut a, cell, Item::Module(first), Where::Behind, "mono")?;
    let names = |a: &Studio| -> Vec<String> {
        let all = lane(a, cell).sound.modules;
        all.iter().map(|m| m.title()).collect()
    };
    assert_eq!(names(&a), ["Wide", "Mono"]);
    // Another class of the same file takes its place.
    a.plugin_place(owner, plugin("late"), true)?;
    assert_eq!(names(&a), ["Wide", "Late"]);
    // The page is about the chain it is in.
    let uid = lane(&a, cell).sound.modules[1]
        .hosted
        .as_ref()
        .unwrap()
        .uid();
    a.show_plugin(uid)?;
    a.refresh_tools(900.);
    assert_eq!(a.way(), cell);
    assert_eq!(a.hosted_seats().len(), 2);
    draw(&mut a, 1440., 900.)?;
    let (seat, on, p) = a.hosted_seat().unwrap();
    assert_eq!((seat.way, on, p.uid()), (cell, true, uid));
    a.plugin_move(seat, -1)?;
    assert_eq!(names(&a), ["Late", "Wide"]);
    // A note effect goes ahead of the instrument of a layer, not the container.
    assert!(place(&mut a, top, Item::Rig, Where::Behind, "octave").is_err());
    place(&mut a, top, Item::Cell(id), Where::Inside, "octave")?;
    let player = Seat {
        owner,
        way: cell,
        spot: Spot::Player(0),
    };
    assert!(a.now.session.plugin(player).is_some());
    // An instrument plays in a layer of its own, or in place of one.
    place(&mut a, top, Item::Cell(id), Where::Behind, "multi")?;
    let r = lane(&a, top).rig.unwrap();
    assert_eq!(r.cells.len(), 3);
    assert!(r.cells[1].lane.instrument().is_some());
    place(&mut a, top, Item::Cell(id), Where::Instead, "multi")?;
    assert!(lane(&a, cell).instrument().is_some());
    assert!(a.now.session.tracks[0].lane.plugin.is_none());
    // Each of them goes again.
    let own = Seat {
        spot: Spot::Own,
        ..player
    };
    a.plugin_remove(own, "it")?;
    a.plugin_remove(player, "it")?;
    let seats = a.hosted_seats();
    let seat = seats.iter().find(|s| s.2.uid() == uid).unwrap().0;
    a.plugin_remove(seat, "it")?;
    assert_eq!(names(&a), ["Wide"]);
    let l = lane(&a, cell);
    assert!(l.players.is_empty() && l.plugin.is_none());
    while a.now.session.tracks[0]
        .lane
        .rig
        .as_ref()
        .is_some_and(|r| r.cells.len() > 1)
    {
        let last = lane(&a, top).rig.unwrap().cells.last().unwrap().id;
        a.now.session.tracks[0].remove_cell(top.then(last))?;
    }
    a.now.session.tracks[0].disclose()?;
    assert_eq!(a.now.session.tracks[0].lane.sound.len(), 1);
    a.now.session.tracks[0].lane.sound = Default::default();
    assert_eq!(a.now.session.tracks[0].lane.voice, clean.voice);
    Ok(())
}
