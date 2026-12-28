// SPDX-License-Identifier: GPL-3.0-or-later
//! What hosted plug-ins of either format may offer and ask besides sound and
//! settings, through the synthetic guests.
use super::{
    helper::News,
    live::{self, Instance, Job, Status, Word},
    live_tests::{failed, hear, left, plugin, until, LONG},
    offers::{self, Channel, Curve, Item, Mark, Page, Tell, Voices, What},
    studio_tests::{close, notes, put, set, song, studio_of, track},
    tests::{compile_with, setup},
    *,
};
use crate::{
    audio::{simulated::Output as Speakers, tests::render, Graph, Playback, BLOCK, RATE},
    session::{hosted::Seat, Session},
};
use std::sync::atomic::Ordering::SeqCst;

/// The guests of a format, built once for all tests of a run.
fn file(ending: &str) -> &'static Path {
    static CLAP: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    static VST3: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let (cell, folder) = match ending {
        "clap" => (&CLAP, "guest-plugins-clap"),
        _ => (&VST3, "guest-plugins-vst3"),
    };
    cell.get_or_init(|| {
        let dir = std::env::current_exe().unwrap().with_file_name(folder);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let name = format!("Guest-{}.{ending}", std::process::id());
        compile_with(&dir, &format!("guest_{ending}.c"), &name, "-DPLAIN")
    })
}
/// One of the CLAP guests, approved for this test.
pub(crate) fn guest(name: &str) -> Plugin {
    studio_of(file("clap"), &format!("org.trackcraft.guest.{name}"))
}
/// One of the VST3 guests, by its number.
pub(crate) fn guest_vst3(number: u32) -> Plugin {
    studio_of(
        file("vst3"),
        &format!("545241434B47554553540000{number:08X}"),
    )
}
/// The guests with editors, one of each format that lies in a window.
pub(crate) fn with_views() -> (PathBuf, PathBuf) {
    static BUILT: std::sync::OnceLock<(PathBuf, PathBuf)> = std::sync::OnceLock::new();
    let built = BUILT.get_or_init(|| {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.with_file_name("guest-views");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let name = |ending: &str| format!("Views-{}.{ending}", std::process::id());
        (
            compile_with(&dir, "guest_clap.c", &name("clap"), "-DVIEW"),
            compile_with(&dir, "guest_vst3.c", &name("vst3"), "-DVIEW"),
        )
    });
    built.clone()
}
/// One of the CLAP guests, with its editor.
pub(crate) fn guest_with_view(name: &str) -> Plugin {
    studio_of(&with_views().0, &format!("org.trackcraft.guest.{name}"))
}
pub(super) fn running(s: &Session, seat: Seat) -> Arc<Instance> {
    let i = live::find(plugin(s, seat).uid()).expect("not running");
    assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
    i.hurry(100);
    i
}

/// What a plug-in had, though no parameter tells, is known after a crash, along
/// with a value that moved right before it.
#[test]
fn the_sound_before_a_crash_is_known_after_it() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 2_000_000)?;
    let seat = put(&mut s, track(0), &guest("memory"))?;
    let plain = left(&render(&song(1, 12_000)?)?);
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    assert!(
        i.last(plugin(&s, seat)).is_none(),
        "nothing has changed yet"
    );
    i.set(1000, 0.25);
    let end = Instant::now() + LONG;
    let last = loop {
        hear(&mut out, 1);
        if let Some(p) = i.last(plugin(&s, seat)) {
            break p;
        }
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(1));
    };
    i.set(1001, 1.);
    while !matches!(i.status(), Status::Failed(_)) {
        hear(&mut out, 1);
        assert!(Instant::now() < end);
    }
    assert!(failed(&i).contains("crashed"));
    // What it was told last is known as well, so it is up to the caller not to
    // go back there.
    let crashed = i.last(plugin(&s, seat)).context("forgotten")?;
    assert_eq!(crashed.params()[1].value, 1.);
    drop((play, out));
    live::retire(i.uid());
    *s.plugin_mut(seat).unwrap() = last;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let new = running(&s, seat);
    assert!(!Arc::ptr_eq(&new, &i));
    let want: Vec<f32> = plain[..5120].iter().map(|x| x * 0.25).collect();
    close(&want, &hear(&mut out, 10), 1e-6);
    Ok(())
}

/// Plays block after block until something is as it should be.
pub(super) fn play_until(out: &mut Speakers, what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + LONG;
    while !done() {
        hear(out, 1);
        assert!(Instant::now() < end, "still waiting: {what}");
        thread::sleep(Duration::from_millis(1));
    }
}
/// A song with one guest that plays, and one with an instrument.
fn alone(name: &str) -> Result<(Session, Seat)> {
    alone_with(guest(name))
}
fn alone_with(guest: Plugin) -> Result<(Session, Seat)> {
    let mut s = song(1, 2_000_000)?;
    if guest.instrument {
        s.tracks = vec![notes(&[(0, 60, 24, 100)])?];
    }
    let seat = put(&mut s, track(0), &guest)?;
    Ok((s, seat))
}
/// The same signal with an end that does not take long to get to.
fn shorten(s: &mut Session) -> Result<()> {
    let new = song(1, 60_000)?.tracks.remove(0);
    let old = std::mem::replace(&mut s.tracks[0], new);
    s.tracks[0].lane.sound = old.lane.sound;
    Ok(())
}
fn said(i: &Instance) -> Vec<String> {
    i.sayings().into_iter().map(|s| s.1).collect()
}

/// Names of keys, voices and exclusive messages of an instrument.
#[test]
fn an_instrument_names_its_keys_and_takes_messages() -> Result<()> {
    let _dir = setup();
    let (s, seat) = alone("kit")?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    play_until(&mut out, "offers", || !i.offers().keys.is_empty());
    let offers = i.offers();
    let name = |channel, key| offers.key(channel, key).map(String::from);
    assert_eq!(name(0, 36).as_deref(), Some("Drum"));
    assert_eq!(name(3, 36).as_deref(), Some("Drum"));
    assert_eq!(name(0, 38).as_deref(), Some("Snare"));
    assert_eq!((name(1, 38), name(1, 40)), (None, None));
    assert_eq!(name(3, 38).as_deref(), Some("Anything"));
    let voices = |now| Voices {
        now,
        most: 64,
        overlap: true,
    };
    assert_eq!(offers.voices, Some(voices(8)));
    assert_eq!(
        offers.speaks,
        ["Notes with expression", "MIDI", "MIDI with MPE"]
    );
    assert!(offers.takes && offers.gives);
    // Both can change while it plays.
    i.set(1001, 3.);
    i.set(1002, 1.);
    let bold = || i.offers().key(0, 36) == Some("Big drum");
    play_until(&mut out, "another name", bold);
    assert_eq!(i.offers().voices, Some(voices(3)));

    // A message there and back, byte by byte.
    let message = |size: usize| {
        let inside = (0..size - 2).map(|n| (n % 127) as u8);
        [0xf0]
            .into_iter()
            .chain(inside)
            .chain([0xf7])
            .collect::<Vec<_>>()
    };
    let higher = |m: &[u8]| {
        let mut m = m.to_vec();
        let last = m.len() - 1;
        m[1..last].iter_mut().for_each(|b| *b = (*b + 1) & 127);
        m
    };
    for size in [2, 3, 1000, long::LONGEST] {
        let sent = message(size);
        let before = i.longs.load(SeqCst);
        i.order(Job::Exclusive(sent.clone()));
        play_until(&mut out, "echo", || i.longs.load(SeqCst) > before);
        assert_eq!(i.exclusive(), [higher(&sent)], "{size}");
    }
    assert_eq!(i.dropped.load(SeqCst), 0);
    // Too long, not a message at all, and too long from the plug-in.
    for bad in [message(long::LONGEST + 1), vec![0x90, 1, 2]] {
        let before = i.dropped.load(SeqCst);
        i.order(Job::Exclusive(bad));
        play_until(&mut out, "refusal", || i.dropped.load(SeqCst) > before);
    }
    until(&i, |w| {
        w.iter().filter(|w| matches!(w, Word::Problem(_))).count() == 2
    });
    i.set(1000, 65_536.);
    play_until(&mut out, "a long one", || i.longs.load(SeqCst) == 5);
    assert_eq!(i.exclusive()[0].len(), 65_536);
    i.set(1000, 65_537.);
    play_until(&mut out, "one too long", || i.dropped.load(SeqCst) == 3);
    assert_eq!((i.longs.load(SeqCst), i.status()), (5, Status::Running));
    Ok(())
}

/// More messages than one block takes are left out and counted, in every kind of
/// process, and what is sent while nothing plays arrives as well.
#[test]
fn messages_beyond_the_room_are_counted() -> Result<()> {
    let _dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let (s, seat) = alone("kit")?;
        let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let i = running(&s, seat);
        hear(&mut out, 4);
        // Three of these fit into the room of one block.
        let sent = [&[0xf0][..], &[1; 19_998], &[0xf7]].concat();
        let back = [&[0xf0][..], &[2; 19_998], &[0xf7]].concat();
        for _ in 0..40 {
            i.order(Job::Exclusive(sent.clone()));
        }
        let end = Instant::now() + LONG;
        while i.dropped.load(SeqCst) == 0 {
            assert!(Instant::now() < end);
            thread::sleep(Duration::from_millis(1));
        }
        let all = || i.longs.load(SeqCst) + i.dropped.load(SeqCst);
        play_until(&mut out, "all of them", || all() == 40);
        assert!(i.longs.load(SeqCst) >= 3);
        assert!(i.exclusive().iter().all(|m| *m == back));
        assert_eq!(i.status(), Status::Running);
        drop(play);
    }
    Ok(())
}

/// Remote pages, marks on its parameters, its track and its menu.
#[test]
fn an_effect_hears_what_is_around_its_knobs() -> Result<()> {
    let _dir = setup();
    let (s, seat) = alone("knobs")?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    play_until(&mut out, "offers", || !i.offers().pages.is_empty());
    let page = |id, name: &str, params, preset| Page {
        id,
        section: "Sound".into(),
        name: name.into(),
        params,
        preset,
    };
    let down = std::array::from_fn(|n| Some(1008 - n as u32));
    let mut rest = [None; 8];
    rest[2] = Some(1000);
    let want = [
        page(500, "Main", down, false),
        page(501, "Rest", rest, true),
    ];
    assert_eq!(i.offers().pages, want);
    assert!(i.offers().marks && i.offers().track && i.offers().menu);

    let place = offers::Track {
        name: "Lead \u{e9}".into(),
        color: Some([1, 20, 255]),
        kind: Channel::Bus,
    };
    let mark = |curve, control: Option<&str>| Mark {
        id: 1002,
        curve,
        control: control.map(String::from),
        color: [9, 8, 7],
    };
    i.introduce(place.clone(), vec![mark(Curve::Playing, Some("Knob 5"))]);
    // The same again is no news.
    i.introduce(place.clone(), vec![mark(Curve::Playing, Some("Knob 5"))]);
    i.introduce(place.clone(), vec![mark(Curve::Recording, None)]);
    i.introduce(place, vec![]);
    play_until(&mut out, "marks", || said(&i).len() == 7);
    let want = [
        "track Lead \u{e9}, 255 1 20 255, 23, 2 stereo",
        "mapping 1002 1 255 9 8 7 Knob 5 Knob 5",
        "automation 1002 2 255 9 8 7",
        "mapping 1002 0 none - -",
        "automation 1002 3 255 9 8 7",
        "mapping 1002 0 none - -",
        "automation 1002 0 none",
    ];
    assert_eq!(said(&i), want);
    Ok(())
}

/// The plug-in's entries in the program's menu, and the program's in its own.
#[test]
fn menus_go_both_ways() -> Result<()> {
    let _dir = setup();
    let (s, seat) = alone("knobs")?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    let menu = |param: Option<u32>| {
        i.order(Job::Menu(param));
        let all = until(&i, |w| {
            w.iter()
                .any(|w| matches!(w, Word::Menu(p, _) if *p == param))
        });
        let found = all.into_iter().find_map(|w| match w {
            Word::Menu(p, items) if p == param => Some(items),
            _ => None,
        });
        found.unwrap()
    };
    let item = |text: &str, on, checked, depth, what| Item {
        text: text.into(),
        on,
        checked,
        depth,
        what,
    };
    let of_knob = |fine| {
        vec![
            item("Knob", true, false, 0, What::Title),
            item("To the top", true, false, 0, What::Entry(1)),
            item("Not now", false, false, 0, What::Entry(2)),
            item("", true, false, 0, What::Line),
            item("More", true, false, 0, What::Menu),
            item("Fine steps", true, fine, 1, What::Entry(3)),
        ]
    };
    assert_eq!(menu(Some(1002)), of_knob(false));
    assert_eq!(menu(None), [item("About", true, false, 0, What::Entry(9))]);
    i.order(Job::Tell(Tell::Pick(Some(1002), 3)));
    i.order(Job::Tell(Tell::Pick(Some(1002), 1)));
    i.order(Job::Tell(Tell::Pick(None, 9)));
    play_until(&mut out, "choices", || said(&i).len() == 3);
    assert_eq!(
        said(&i),
        ["chosen 1 1002 3", "chosen 1 1002 1", "chosen 0 0 9"]
    );
    assert_eq!(menu(Some(1002)), of_knob(true));
    // It moved the parameter itself and said so.
    i.order(Job::Params);
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Params(_))));
    let Some(Word::Params(params)) = all.last() else {
        panic!()
    };
    assert_eq!(params[2].value, 1.);
    // One that is refused is only a problem.
    i.order(Job::Tell(Tell::Pick(Some(1002), 2)));
    until(&i, |w| w.iter().any(|w| matches!(w, Word::Problem(_))));

    // From inside of the plug-in: its menu is to be shown, an entry of the
    // program is chosen, and other things that it asks for.
    let (s, seat) = alone("wishes")?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    assert_eq!(i.text(1001, 0.5), None);
    play_until(&mut out, "words", || {
        i.text(1001, 0.5).as_deref() == Some("0.50")
    });
    for (wish, news) in [
        (1., News::Values),
        (2., News::Texts),
        (3., News::Clear(1001)),
        (4., News::Page(501)),
        (5., News::Menu(Some(1001))),
        (6., News::Do(1001, offers::Deed::Reset)),
        (7., News::Said(1, "Hello".into())),
    ] {
        i.set(1000, wish);
        let end = Instant::now() + LONG;
        let mut heard = vec![];
        while !heard.contains(&Word::News(news.clone())) {
            hear(&mut out, 1);
            heard.extend(i.listen());
            assert!(Instant::now() < end, "{news:?} is not in {heard:?}");
            thread::sleep(Duration::from_millis(1));
        }
    }
    // Its words for values are asked for again.
    play_until(&mut out, "words", || {
        i.text(1001, 0.5).as_deref() == Some("<0.50>")
    });
    Ok(())
}

/// Helpers of the program do the plug-in's work, or the plug-in does it alone
/// where there are none, and nobody hears a difference.
#[test]
fn work_is_shared_out_within_a_block() -> Result<()> {
    let _dir = setup();
    let (mut s, seat) = alone("crew")?;
    shorten(&mut s)?;
    let bare = left(&render(&song(1, 60_000)?)?);
    let half: Vec<f32> = bare.iter().map(|x| x * 0.5).collect();
    for tasks in [1., 3., 64.] {
        set(&mut s, seat, 0, tasks);
        for apart in [Apart::Own, Apart::Together, Apart::Inside] {
            Rules::set_all(apart)?;
            assert_eq!(left(&render(&s)?), half, "{tasks} {apart:?}");
            let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
            running(&s, seat);
            assert_eq!(hear(&mut out, 20), half[..10_240], "{tasks} {apart:?}");
        }
    }
    Ok(())
}

/// Other choices of channels, by either way that the format has.
#[test]
fn ports_can_be_chosen_and_rest_while_nothing_needs_them() -> Result<()> {
    let _dir = setup();
    let (mut s, seat) = alone("shapes")?;
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    play_until(&mut out, "offers", || !i.offers().layouts.is_empty());
    let offers = i.offers();
    let names: Vec<_> = offers.layouts.iter().map(|l| (l.id, &l.name[..])).collect();
    assert_eq!(names, [(70, "Two channels"), (71, "One channel")]);
    assert_eq!(offers.layout, Some(70));
    // Nothing listens to the second input or takes the second output.
    let ports = |all: &[offers::Port]| -> Vec<(String, u8, bool, bool)> {
        let one = |p: &offers::Port| (p.name.clone(), p.channels, p.main, p.on);
        all.iter().map(one).collect()
    };
    let want = |second: &str, on| {
        [
            ("Main".into(), 2, true, true),
            (second.into(), 2, false, on),
        ]
    };
    assert_eq!(ports(&offers.inputs), want("Key", false));
    assert_eq!(ports(&offers.outputs), want("Low", false));
    drop((play, out));

    // The mix of both channels, at half its level in the one-channel layout.
    s.plugin_mut(seat).unwrap().layout = Some(71);
    let pcm = render(&song(1, 60_000)?)?;
    shorten(&mut s)?;
    let one: Vec<f32> = pcm.chunks(2).map(|f| (f[0] + f[1]) * 0.25).collect();
    close(&one, &left(&render(&s)?), 1e-7);
    // The choice is kept with the project, and only then.
    let text = serde_json::to_string(plugin(&s, seat))?;
    assert_eq!(serde_json::from_str::<Plugin>(&text)?, *plugin(&s, seat));
    s.plugin_mut(seat).unwrap().layout = None;
    assert!(text.contains("\"layout\":71"));
    assert!(!serde_json::to_string(plugin(&s, seat))?.contains("layout"));

    // The same for a plug-in that is told the channels.
    let (mut s, seat) = alone("memory")?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    play_until(&mut out, "offers", || !i.offers().layouts.is_empty());
    let all = i.offers().layouts;
    assert_eq!(all.len(), 2, "{all:?}");
    let one = all
        .iter()
        .find(|l| l.name.contains("Mono") || l.name.contains("One"));
    s.plugin_mut(seat).unwrap().layout = Some(one.context("no single channel")?.id);
    shorten(&mut s)?;
    let new = render(&s)?;
    let mono: Vec<f32> = pcm.chunks(2).map(|f| (f[0] + f[1]) * 0.5).collect();
    close(&mono, &left(&new), 1e-7);
    Ok(())
}

/// How long it rings on can change, and what is rendered follows.
#[test]
fn a_new_tail_is_told_and_rendered() -> Result<()> {
    let _dir = setup();
    let (mut s, seat) = alone("rings")?;
    assert_eq!(plugin(&s, seat).has().tail, 4800);
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    hear(&mut out, 4);
    i.set(1000, 30_000.);
    let end = Instant::now() + LONG;
    let mut heard = vec![];
    while !heard.contains(&Word::News(News::Tail(30_000))) {
        hear(&mut out, 1);
        heard.extend(i.listen());
        assert!(Instant::now() < end, "{heard:?}");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(i.has().tail, 30_000);
    drop((play, out));
    s.tracks = song(1, 6000)?.tracks;
    let seat = put(&mut s, track(0), &guest("rings"))?;
    set(&mut s, seat, 0, 30_000.);
    s.plugin_mut(seat).unwrap().note(i.has());
    let pcm = render(&s)?;
    assert_eq!(pcm.len(), 36_000 * 2);
    assert_ne!(pcm[35_998 * 2], 0.);
    Ok(())
}

/// A state says whether it is for a project or a preset.
#[test]
fn a_state_knows_what_it_is_for() -> Result<()> {
    let _dir = setup();
    let (s, seat) = alone("purpose")?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    play_until(&mut out, "opening", || said(&i).len() == 1);
    i.set(1000, 0.25);
    hear(&mut out, 2);
    i.order(Job::Keep);
    let kept = until(&i, |w| w.iter().any(|w| matches!(w, Word::Kept(_))));
    let Some(Word::Kept(state)) = kept.last() else {
        panic!()
    };
    i.order(Job::Save);
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Saved(..))));
    let Some(Word::Saved(params, whole)) = all.last() else {
        panic!()
    };
    assert_eq!(params[0].value, 0.25);
    i.set(1000, 3.);
    hear(&mut out, 2);
    i.order(Job::Take(state.bytes()?.to_vec()));
    i.order(Job::Load(whole.clone(), vec![]));
    play_until(&mut out, "states", || said(&i).len() == 3);
    let want = [
        "made for 3, loaded for 3",
        "made for 1, loaded for 1",
        "made for 3, loaded for 3",
    ];
    assert_eq!(said(&i), want);
    Ok(())
}

/// Timers and files are watched while it plays, without any editor.
#[test]
fn timers_and_files_are_watched_without_an_editor() -> Result<()> {
    let _dir = setup();
    for apart in Apart::ALL {
        Rules::set_all(apart)?;
        let (s, seat) = alone("clock")?;
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let i = running(&s, seat);
        let end = Instant::now() + LONG;
        loop {
            hear(&mut out, 2);
            i.order(Job::Params);
            let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Params(_))));
            let Some(Word::Params(p)) = all.last() else {
                panic!()
            };
            let (ticks, reads) = (p[0].value, p[1].value);
            assert!(reads <= ticks);
            if reads >= 5. {
                break;
            }
            assert!(Instant::now() < end, "{apart:?}: {ticks} {reads}");
            thread::sleep(Duration::from_millis(5));
        }
    }
    Ok(())
}

// ---- VST3 ---------------------------------------------------------------------

/// What the controller of a guest wrote down, from its state.
fn written(i: &Instance) -> Vec<String> {
    i.order(Job::Save);
    let all = until(i, |w| w.iter().any(|w| matches!(w, Word::Saved(..))));
    let Some(Word::Saved(_, state)) = all.last() else {
        panic!()
    };
    let bytes = state.bytes().unwrap();
    // The length of the first half, eight values, and the text.
    let (component, _) = presets::halves(bytes).unwrap();
    let text = &component[64..];
    let end = text.iter().position(|b| *b == 0).unwrap();
    let text = String::from_utf8_lossy(&text[..end]).into_owned();
    text.split_terminator(';').map(String::from).collect()
}

/// Two parts with programs of their own, names of keys, and messages.
#[test]
fn parts_have_programs_and_names() -> Result<()> {
    let _dir = setup();
    let (s, seat) = alone_with(guest_vst3(1))?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    play_until(&mut out, "offers", || !i.offers().programs.is_empty());
    let programs = |low, high| {
        let one = |unit: i32, name: &str, part: &str, word: &str, count, now| offers::Programs {
            list: 50 + unit,
            unit,
            part: part.into(),
            name: name.into(),
            names: (1..=count).map(|n| format!("{word} {n}")).collect(),
            param: Some(unit as u32),
            now: Some(now),
        };
        vec![
            one(1, "Basses", "Low", "Bass", 3, low),
            one(2, "Leads", "High", "Lead", 4, high),
        ]
    };
    assert_eq!(i.offers().programs, programs(0, 3));
    let name = |channel| i.offers().key(channel, 36).map(String::from);
    assert_eq!(
        (name(0).as_deref(), name(7).as_deref()),
        (Some("Thump 1"), Some("Thump 1"))
    );
    assert_eq!(
        (name(8), i.offers().key(0, 37).map(String::from)),
        (None, None)
    );
    i.order(Job::Tell(Tell::Program(51, 2)));
    i.order(Job::Tell(Tell::Program(52, 1)));
    play_until(&mut out, "programs", || {
        i.offers().programs == programs(2, 1)
    });
    assert_eq!(name(0).as_deref(), Some("Thump 3"));
    // The processor has heard of it as well.
    i.order(Job::Params);
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Params(_))));
    assert!(
        !all.iter().any(|w| matches!(w, Word::Problem(_))),
        "{all:?}"
    );
    i.order(Job::Tell(Tell::Program(51, 3)));
    i.order(Job::Tell(Tell::Program(60, 0)));
    until(&i, |w| {
        w.iter().filter(|w| matches!(w, Word::Problem(_))).count() == 2
    });

    assert!(i.offers().takes && i.offers().gives);
    let sent = [&[0xf0][..], &[5; 40_000], &[0xf7]].concat();
    i.order(Job::Exclusive(sent));
    play_until(&mut out, "echo", || i.longs.load(SeqCst) == 1);
    assert_eq!(
        i.exclusive(),
        [[&[0xf0][..], &[6; 40_000], &[0xf7]].concat()]
    );
    i.set(3, 0.5);
    play_until(&mut out, "its own", || i.longs.load(SeqCst) == 2);
    assert_eq!(i.exclusive(), [[0xf0, 9, 0, 0, 0xf7]]);
    i.set(3, 1.);
    play_until(&mut out, "one too long", || i.dropped.load(SeqCst) == 1);
    assert_eq!(i.status(), Status::Running);
    Ok(())
}

/// A plug-in that works in 64 bits alone sounds like any other, is told which
/// channels are silent, and its own silence is one.
#[test]
fn sixty_four_bits_and_silence() -> Result<()> {
    let _dir = setup();
    let mut s = song(2, 6000)?;
    let plain = render(&s)?;
    let seat = put(&mut s, track(0), &guest_vst3(2))?;
    // Half of the level is no change, and nothing is lost on the way.
    assert_eq!(render(&s)?, plain);
    s.plugin_mut(seat).unwrap().set(1, 1.)?;
    let twice = render(&s)?;
    s.plugin_mut(seat).unwrap().set(1, 0.5)?;
    let one = render(&{
        let mut s = song(1, 6000)?;
        put(&mut s, track(0), &guest_vst3(2))?;
        s
    })?;
    let want: Vec<f32> = plain.iter().zip(&one).map(|(a, b)| a + b).collect();
    close(&twice, &want, 1e-6);
    let (_play, _out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    let end = Instant::now() + LONG;
    while !i.offers().doubles {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(1));
    }
    drop((_play, _out));
    // It rings on for a time that it only tells while it runs. The end is
    // silent, although the plug-in left something in its buffers.
    s.plugin_mut(seat).unwrap().set(2, 0.25)?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    play_until(&mut out, "its tail", || i.has().tail == 12_000);
    s.plugin_mut(seat).unwrap().note(i.has());
    let long = render(&s)?;
    assert_eq!(long.len(), 18_000 * 2);
    close(&long[..12_000], &plain, 0.);
    assert!(long[12_000..].iter().all(|x| *x == 0.));
    Ok(())
}

/// Another port, other names and values, menus, edits, and where it is.
#[test]
fn a_controller_asks_and_is_told() -> Result<()> {
    let _dir = setup();
    let (s, seat) = alone_with(guest_vst3(3))?;
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let i = running(&s, seat);
    let mut wait = |ask: f64, news: Word| {
        i.set(1, ask / 20.);
        let end = Instant::now() + LONG;
        let mut heard = vec![];
        while !heard.contains(&news) {
            hear(&mut out, 1);
            heard.extend(i.listen());
            assert!(Instant::now() < end, "{news:?} is not in {heard:?}");
            thread::sleep(Duration::from_millis(1));
        }
        heard
    };
    wait(1., Word::News(News::Values));
    wait(2., Word::News(News::Rescan));
    wait(3., Word::News(News::Shape));
    let menu = wait(4., Word::News(News::Menu(Some(2))));
    assert!(menu.contains(&Word::News(News::Do(2, offers::Deed::Reset))));
    let edit = wait(6., Word::News(News::End(2)));
    let edits: Vec<_> = edit
        .iter()
        .filter(|w| {
            matches!(
                w,
                Word::News(News::Begin(_) | News::Set(2, _) | News::End(_))
            )
        })
        .collect();
    let want = [News::Begin(2), News::Set(2, 0.75), News::End(2)].map(Word::News);
    assert_eq!(edits, want.iter().collect::<Vec<_>>());
    wait(5., Word::News(News::Offers));
    let end = Instant::now() + LONG;
    while i.has().outs.len() != 1 || i.offers().outputs.len() != 2 {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(i.has().outs[0].name, "Extra");
    i.order(Job::Params);
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Params(_))));
    let Some(Word::Params(params)) = all.last() else {
        panic!()
    };
    assert_eq!((&params[1].name[..], params[1].value), ("Loudness", 0.75));
    assert!(params[2].bypass);

    // The menu that it put up, with its own entries alone.
    i.order(Job::Menu(Some(2)));
    let all = until(&i, |w| w.iter().any(|w| matches!(w, Word::Menu(..))));
    let Some(Word::Menu(_, items)) = all.last() else {
        panic!()
    };
    let item = |text: &str, on, checked, depth, what| Item {
        text: text.into(),
        on,
        checked,
        depth,
        what,
    };
    let want = [
        item("Reset it", true, false, 0, What::Entry(0)),
        item("", true, false, 0, What::Line),
        item("Deeper", true, false, 0, What::Menu),
        item("Ticked", true, true, 1, What::Entry(3)),
        item("Not now", false, false, 1, What::Entry(4)),
    ];
    assert_eq!(*items, want);
    i.order(Job::Tell(Tell::Pick(Some(2), 3)));
    i.order(Job::Tell(Tell::Pick(Some(2), 4)));
    until(&i, |w| w.iter().any(|w| matches!(w, Word::Problem(_))));

    let place = offers::Track {
        name: "Bass".into(),
        color: Some([1, 32, 255]),
        kind: Channel::Track,
    };
    let mark = |curve| Mark {
        id: 2,
        curve,
        control: None,
        color: [0; 3],
    };
    i.introduce(place.clone(), vec![mark(Curve::Playing)]);
    i.introduce(place.clone(), vec![mark(Curve::Recording)]);
    i.introduce(place, vec![]);
    i.order(Job::Keep);
    let kept = until(&i, |w| w.iter().any(|w| matches!(w, Word::Kept(_))));
    let Some(Word::Kept(state)) = kept.last() else {
        panic!()
    };
    let state = state.bytes()?.to_vec();
    i.order(Job::Take(state));
    let mut all = written(&i);
    // How often its state is taken down meanwhile is a matter of time.
    all.dedup();
    let plain = |t: &String| !t.starts_with("saved for Project");
    let all: Vec<_> = all.into_iter().filter(plain).collect();
    let want = [
        "loaded for Project",
        "chosen 6",
        "chosen 7",
        "track Bass, 4, ff0120ff, 0",
        "automation 1",
        "automation 3",
        "automation 0",
        "saved for nothing",
        "loaded for nothing",
    ];
    assert_eq!(all, want);
    Ok(())
}

/// Position, tempo, meter and loop, as the tempo map has them.
#[test]
fn a_vst3_plugin_knows_where_the_song_is() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 250_000)?;
    s.timing(crate::session::Marker {
        frame: 96_000,
        bpm: 90.into(),
        meter: 3,
    })?;
    let seat = put(&mut s, track(0), &guest_vst3(4))?;
    let mut ask = |what: f64, cycle: Option<(u64, u64)>, at: u64| -> Result<f32> {
        s.plugin_mut(seat).unwrap().set(1, what / 20.)?;
        s.cycle = cycle;
        let mut g = Graph::new(&s, at, cycle.is_some())?;
        let mut out = [[0.; 2]; BLOCK];
        g.block(&mut out)?;
        Ok(out[0][0] * 1000.)
    };
    let near = |x: f32, y: f32| assert!((x - y).abs() < 1e-2, "{x} and {y}");
    let cycle = Some((24_000, 72_000));
    for (what, cycle, at, want) in [
        (0., None, 0, 120.),
        (0., None, 100_000, 90.),
        (1., None, 0, 4.),
        (1., None, 100_000, 3.),
        (2., None, 0, 4.),
        (3., None, 48_000, 2.),
        (3., None, 96_000 + 32_000 * 4, 8.),
        (4., None, 96_000 + 32_000 * 4, 7.),
        (5., cycle, 24_000, 1.),
        (6., cycle, 24_000, 3.),
        (7., None, 48_000, 48.),
        (8., None, 0, 1.),
        (9., None, 0, 0.),
        (9., cycle, 24_000, 1.),
        (10., None, 0, 1.),
    ] {
        near(ask(what, cycle, at)?, want);
    }
    Ok(())
}

/// Pressure and a move along the key go to the kinds of note expression that
/// the plug-in ties them to, on their frame.
#[test]
fn notes_move_in_the_plugins_own_ways() -> Result<()> {
    let _dir = setup();
    let mut host = Host::open(&guest_vst3(1))?;
    let touch = |at, lane, value| Touch {
        at,
        key: 60,
        lane,
        value,
    };
    let mut pcm = [0.; 2 * 64];
    let touches = [
        touch(10, Lane::Pressure, 0.5),
        touch(20, Lane::Timbre, 1.),
        touch(30, Lane::Pitch, 60.),
        touch(40, Lane::Gain, 2.),
    ];
    host.process_touched(&mut pcm, &[(5, 60, 127)], &touches)?;
    for (i, f) in pcm.chunks(2).enumerate() {
        let on = |from: usize, value: f32| if i >= from { value } else { 0. };
        let left = on(5, 1.) + on(10, 0.5);
        let right = on(5, 1.) + on(20, 1.) + on(30, 0.25);
        assert_eq!(f, [left, right], "{i}");
    }
    Ok(())
}
