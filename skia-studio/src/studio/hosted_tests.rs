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

fn draw(a: &mut Studio, w: f32, h: f32) -> Result<()> {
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
fn press(a: &mut Studio, key: &str) -> Result<()> {
    let chord = keymap::Chord::parse(key).context("no such key")?;
    let held = |m| chord.mods & m != 0;
    a.modifiers(held(keymap::SHIFT), held(keymap::CTRL), held(keymap::ALT));
    let done = a.key(chord, false);
    a.modifiers(false, false, false);
    a.refresh_tools(900.);
    done
}
/// A project with one audio track that holds these effects.
fn project(names: &[&str]) -> Result<Studio> {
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
fn play(a: &mut Studio) -> Result<Speakers> {
    (a.looping, a.cursor) = (false, 0);
    let (p, out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.play = Some(p);
    a.live.base = Some(a.now.session.clone());
    Ok(out)
}
fn value(a: &Studio, label: &str) -> String {
    let mut all = a.panel.tools.iter();
    let found = all.find(|t| t.label == label);
    found
        .unwrap_or_else(|| panic!("no control {label}"))
        .value
        .clone()
}
/// Use the control with this label, as a click does.
fn click(a: &mut Studio, label: &str, d: i32) -> Result<()> {
    let mut all = a.panel.tools.iter();
    let k = all.position(|t| t.label == label);
    let k = k.unwrap_or_else(|| panic!("no control {label}"));
    a.adjust(k, d)?;
    a.refresh_tools(900.);
    Ok(())
}
/// Tick, with a little sound now and then, until something is so.
fn until(
    a: &mut Studio,
    out: &mut Option<&mut Speakers>,
    what: &str,
    done: impl Fn(&Studio) -> bool,
) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(a) {
        assert!(
            Instant::now() < end,
            "never came: {what}; {}; {:?} {:?} held {:?} writing {}",
            a.status,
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
fn param(a: &Studio, spot: usize, id: u32) -> f64 {
    let s = &a.now.session;
    let (_, _, p) = s.seats()[spot];
    p.params().iter().find(|p| p.id == id).unwrap().value
}
fn uid(a: &Studio, spot: usize) -> u64 {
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
    press(&mut a, "Ctrl+Alt+R")?;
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
    press(&mut a, "Ctrl+Alt+J")?;
    until(&mut a, &mut None, "the list", |a| {
        value(a, "Preset") == "2 to choose from"
    })?;
    for (key, name, level) in [
        ("Ctrl+Alt+J", "Soft", 0.5),
        ("Ctrl+Alt+J", "Loud", 3.),
        ("Ctrl+Alt+H", "Soft", 0.5),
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
    click(&mut a, "Page", -1)?;
    assert_eq!(value(&a, "Listens to"), "Nothing");
    click(&mut a, "Listens to", 1)?;
    let other = a.now.session.tracks[1].lane.name.clone();
    assert_eq!(value(&a, "Listens to"), other);
    click(&mut a, "Taken", 1)?;
    assert_eq!(value(&a, "Taken"), "Before fader");
    // A bus that this track feeds cannot be heard by it.
    let id = a.now.session.routing.add("Group")?;
    a.now.session.tracks[0].lane.routing.output = audio::routing::Output::Bus(id);
    click(&mut a, "Listens to", 1)?;
    assert_eq!(value(&a, "Listens to"), "Nothing");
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
