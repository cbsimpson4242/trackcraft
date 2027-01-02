// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::{shell_tests::*, *};
use super::super::choices::routes::add_sends;
use super::{Key, Lane, Level, Part, Slot, Spot};
use crate::audio::{
    automation::Param,
    routing::{Output, MAX_SENDS},
    sound::{Kind, Module},
};
use layout::Kind as Layout;

fn mixing() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.routing.add("Echo")?;
    a.pick_tracks(vec![1, 2]);
    a.group_tracks()?;
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    Ok(a)
}
fn names(a: &Studio) -> Vec<String> {
    a.mixer.strips.iter().map(|s| s.name.clone()).collect()
}
fn bus(a: &Studio, name: &str) -> audio::routing::Bus {
    let b = a.now.session.routing.buses.iter().find(|b| b.name == name);
    b.unwrap().clone()
}

#[test]
fn strips_follow_rows_folders_and_buses() -> Result<()> {
    let mut a = mixing()?;
    let all = [
        "Prism Arp",
        "Folder 1",
        "Deep Kick",
        "Sub Bass",
        "Glass Chords",
        "Closed Hats",
        "Bell Echo",
        "Echo",
    ];
    assert_eq!(names(&a), all);
    assert_eq!(a.mixer.strips[2].depth, 1);
    assert_eq!(a.mixer.strips[2].output, "Folder 1");
    assert!(matches!(a.mixer.strips[7].lane, Lane::Bus(_)));
    // Folding a strip folds its row as well.
    click(&mut a, Strip(Part::Fold(1)))?;
    see(&mut a);
    assert_eq!((names(&a).len(), a.arrange.rows.len()), (6, 5));
    keys(&mut a, "F")?;
    see(&mut a);
    assert_eq!(names(&a), all);
    // H lists the keys of the mixer.
    keys(&mut a, "H")?;
    let e = a.desk.editor.as_ref().unwrap();
    let first = &commands::registry().list[e.rows[0]];
    assert_eq!((first.category, e.rows.len() > 15), ("Mixer", true));
    keys(&mut a, "Esc")?;
    // A folder without a bus has a strip, but nothing to turn.
    a.folder_bus()?;
    see(&mut a);
    assert!(!a.mixer.strips[1].sounds());
    assert!(!a.hits.iter().any(|h| h.action == Strip(Part::Volume(1))));
    Ok(())
}

#[test]
fn faders_pans_and_switches_of_buses_by_pointer_and_keys() -> Result<()> {
    let mut a = mixing()?;
    let n = steps(&a);
    let h = find(&a, Strip(Part::Volume(1)));
    let (x, y) = middle(h);
    a.press(x, y)?;
    a.motion(x, y + 40.);
    see(&mut a);
    a.motion(x, y + 60.);
    a.release()?;
    let b = bus(&a, "Folder 1");
    assert!(b.gain < 0.9 && b.gain > 0.1 && steps(&a) == n + 1);
    assert_eq!((a.mixer.at, a.arrange.folder.is_some()), (1, true));
    a.secondary(x, y)?;
    assert_eq!(bus(&a, "Folder 1").gain, 1.);
    // Up and Down by a decibel, with Shift by a tenth.
    keys(&mut a, "Down Down Shift+Up")?;
    let db = 20. * bus(&a, "Folder 1").gain.log10();
    assert!((db + 1.9).abs() < 0.01, "{db}");
    keys(&mut a, "Tab Up Up M O")?;
    let b = bus(&a, "Folder 1");
    assert!((b.pan - 0.1).abs() < 0.001 && b.mute && b.solo);
    keys(&mut a, "0")?;
    assert_eq!(bus(&a, "Folder 1").pan, 0.);
    // Tracks take the same keys, and the selection goes along.
    keys(&mut a, "Right Right Shift+Tab Down M E")?;
    assert_eq!((a.now.track, a.mixer.at), (2, 3));
    let l = &a.now.session.tracks[2].lane;
    assert!(l.mute && a.live.armed(2));
    assert!((20. * (l.volume / 0.69).log10() + 1.).abs() < 0.01);
    // The master comes last.
    keys(&mut a, "Ctrl+End Up")?;
    assert_eq!(a.mixer.at, a.mixer.strips.len());
    assert!((a.now.session.master - 0.57 * 1.122).abs() < 0.001);
    assert!(key(&mut a, "M").is_err() && key(&mut a, "E").is_err());
    // A track's own fader gives its strip the focus, and right-click resets it.
    see(&mut a);
    let h = middle(find(&a, Volume(3)));
    a.press(h.0, h.1)?;
    a.release()?;
    assert_eq!(
        (a.now.track, a.mixer.at, a.mixer.spot),
        (3, 4, Spot::Volume)
    );
    see(&mut a);
    a.secondary(h.0, h.1)?;
    assert_eq!(a.now.session.tracks[3].lane.volume, 1.);
    // Selecting a row of the arrangement moves the focus here as well.
    a.show_track(0)?;
    see(&mut a);
    assert_eq!(a.mixer.at, 0);
    Ok(())
}

#[test]
fn outputs_groups_and_sends() -> Result<()> {
    let mut a = mixing()?;
    keys(&mut a, "Ctrl+Home")?;
    see(&mut a);
    click(&mut a, Strip(Part::Output(0)))?;
    go_on(&mut a)?;
    assert_eq!(a.now.session.tracks[0].lane.routing.output, Output::Bus(1));
    see(&mut a);
    let (x, y) = middle(find(&a, Strip(Part::Output(0))));
    a.secondary(x, y)?;
    assert_eq!(a.now.session.tracks[0].lane.routing.output, Output::Master);
    // The first send goes to the return, the next needs a new one.
    click(&mut a, Strip(Part::AddSend(0)))?;
    keys(&mut a, "Down Enter")?;
    see(&mut a);
    assert_eq!(a.mixer.strips[0].sends[0].1, "Echo");
    let h = find(&a, Strip(Part::Send(0, 0)));
    drag(
        &mut a,
        (h.x + 40., h.y + 8.),
        (h.x + 40. + h.w / 4., h.y + 8.),
    )?;
    let level = |a: &Studio| a.now.session.tracks[0].lane.routing.sends[0];
    assert!((level(&a).level - 1.).abs() < 0.03, "{}", level(&a).level);
    a.secondary(h.x + 40., h.y + 8.)?;
    assert!(level(&a).pre);
    keys(&mut a, "N Home Enter Up T")?;
    let l = &a.now.session.tracks[0].lane.routing.sends;
    assert_eq!((l.len(), l[1].pre), (2, true));
    assert_eq!(a.now.session.routing.buses.len(), 3);
    keys(&mut a, "Shift+Delete")?;
    assert_eq!(a.now.session.tracks[0].lane.routing.sends.len(), 1);
    // Nothing may feed itself, however it is asked.
    keys(&mut a, "Ctrl+End Left Tab Tab")?;
    assert_eq!(a.mixer.spot, Spot::Output);
    for _ in 0..6 {
        keys(&mut a, "Enter")?;
        go_on(&mut a)?;
        audio::routing::check(&a.now.session)?;
    }
    // A or Alt+click shows the curve of a control, here as everywhere.
    a.mixer_select(1)?;
    a.mixer.spot = Spot::Pan;
    assert_eq!(a.mixer_focused().map(|p| p.1), Some(Param::Balance));
    see(&mut a);
    hold(&mut a, "Alt");
    click(&mut a, Strip(Part::Volume(1)))?;
    hold(&mut a, "");
    assert_eq!((a.tab, a.layout.kind), (Tab::Tools(10), Layout::Arrange));
    assert!(bus(&a, "Folder 1")
        .curves
        .iter()
        .any(|c| c.param == Param::Volume));
    Ok(())
}

#[test]
fn inserts_open_move_and_switch() -> Result<()> {
    let mut a = mixing()?;
    let mut echo = Module::new(Kind::Lowpass);
    echo.id = 1;
    let mut gain = Module::new(Kind::Gain);
    gain.id = 2;
    a.now.session.tracks[0].lane.sound.enabled = true;
    a.now.session.tracks[0].lane.sound.modules = vec![echo, gain];
    keys(&mut a, "Ctrl+Home")?;
    see(&mut a);
    let slots: Vec<Slot> = a.mixer.strips[0].inserts.iter().map(|i| i.slot).collect();
    let want = [
        Slot::Module(0),
        Slot::Module(1),
        Slot::Device(0),
        Slot::Device(1),
        Slot::Device(2),
    ];
    assert_eq!(slots, want);
    let fx = |a: &Studio| {
        a.now.session.tracks[0]
            .lane
            .chain
            .iter()
            .map(|d| (format!("{:?}", d.fx), d.enabled))
            .collect::<Vec<_>>()
    };
    let was = fx(&a);
    click(&mut a, Strip(Part::Power(0, 2)))?;
    assert_eq!(fx(&a)[0].1, !was[0].1);
    // Dragged over the last device, by keys back again.
    see(&mut a);
    let (from, to) = (
        middle(find(&a, Strip(Part::Insert(0, 2)))),
        middle(find(&a, Strip(Part::Insert(0, 4)))),
    );
    a.press(from.0, from.1)?;
    a.motion(to.0, to.1);
    see(&mut a);
    assert_eq!(a.mixer.carried(), Some((0, 2, 4)));
    a.release()?;
    let now: Vec<String> = fx(&a).into_iter().map(|d| d.0).collect();
    assert_eq!(now, ["Drive", "Delay", "Filter"]);
    see(&mut a);
    a.mixer.spot = Spot::Insert(4);
    keys(&mut a, "Alt+Up Alt+Up")?;
    assert_eq!(fx(&a)[0].0, "Filter");
    // Devices stay behind the modules.
    assert!(key(&mut a, "Alt+Up").is_err());
    a.mixer.spot = Spot::Insert(1);
    keys(&mut a, "Alt+Up B")?;
    let m = &a.now.session.tracks[0].lane.sound.modules;
    assert_eq!((m[0].id, m[0].on, m[1].on), (2, false, true));
    // A click opens the page of what was clicked.
    see(&mut a);
    click(&mut a, Strip(Part::Insert(0, 3)))?;
    assert_eq!(
        (a.tab, a.layout.kind, a.mix.device()),
        (Tab::Devices, Layout::Arrange, 1)
    );
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    click(&mut a, Strip(Part::Insert(0, 0)))?;
    assert_eq!(a.tab, Tab::Tools(6));
    Ok(())
}

#[test]
fn meters_hold_peaks_and_mark_clipping() -> Result<()> {
    let now = Instant::now();
    let later = |ms: u64| now + std::time::Duration::from_millis(ms);
    let mut l = Level::default();
    l.hear(0.8, 0.3, 0.9, now);
    l.hear(0.1, 0.2, 0.9, later(100));
    assert!((l.peak - 0.72).abs() < 1e-6 && l.hold == 0.8 && l.rms == 0.2 && !l.clip);
    l.hear(0., 0., 0.5, later(1000));
    assert_eq!(l.hold, 0.8);
    l.hear(0., 0., 0.5, later(1700));
    assert!((l.hold - 0.4).abs() < 1e-6);
    l.hear(1.2, 0.5, 0.5, later(1800));
    l.hear(0., 0., 0.5, later(9000));
    assert!(l.clip && l.hold < 1.);

    // From the engine to the strips, with buses and loudness.
    let mut a = mixing()?;
    let (p, mut out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.play = Some(p);
    out.settle();
    for _ in 0..90 {
        out.play(2048, Instant::now());
        a.tick()?;
    }
    see(&mut a);
    let kick = a.mixer.level(a.mixer.strips[2].lane);
    let folder = a.mixer.level(a.mixer.strips[1].lane);
    assert!(kick.hold > 0.05 && kick.rms > 0.005 && kick.rms < kick.hold);
    assert!(folder.hold > 0.05 && folder.rms > 0.005);
    let loud = a.mixer.loud;
    assert!(loud.integrated > -40. && loud.short > -40. && loud.peak > loud.integrated);
    assert!(a.mixer.master.rms > 0.005);
    a.mixer.master.clip = true;
    click(&mut a, Strip(Part::Clip(0)))?;
    assert!(!a.mixer.master.clip);
    click(&mut a, Strip(Part::Loud))?;
    assert_eq!(a.mixer.loud.integrated, f32::NEG_INFINITY);
    a.mixer.master.clip = true;
    a.mixer.loud.peak = 2.;
    keys(&mut a, "Backspace")?;
    assert!(!a.mixer.master.clip && a.mixer.loud.peak < 0.);
    a.pause()?;
    // The numbers stay after playback, the bars fall.
    let end = Instant::now() + std::time::Duration::from_secs(20);
    while a.mixer.level(a.mixer.strips[2].lane).peak >= 0.001 {
        assert!(Instant::now() < end, "they stay up");
        std::thread::sleep(std::time::Duration::from_millis(20));
        a.tick()?;
    }
    Ok(())
}

#[test]
fn hundreds_of_strips_scroll() -> Result<()> {
    let mut a = wide(256)?;
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    see(&mut a);
    let shown = a.mixer.shown;
    assert!((8..16).contains(&shown), "{shown}");
    keys(&mut a, "Ctrl+End Left")?;
    see(&mut a);
    assert_eq!((a.now.track, a.mixer.left), (255, 256 - shown));
    assert!(a.hits.iter().any(|h| h.action == Volume(255)));
    // The wheel, and the bar at the bottom.
    assert!(a.shell_wheel(600., 400., 0., 3.));
    assert_eq!(a.mixer.left, 256 - shown - 3);
    let h = find(&a, Strip(Part::Bar));
    a.press(h.x + 2., h.y + 7.)?;
    assert_eq!(a.mixer.left, 0);
    a.motion(h.x + h.w / 2., h.y + 7.);
    a.release()?;
    assert!(a.mixer.left.abs_diff(128 - shown / 2) <= 1);
    // In the panel below there is a mixer too, as in any other layout.
    a.layout_show(Layout::Arrange)?;
    a.action(Action::Tab(Tab::Mixer))?;
    see(&mut a);
    a.show_track(3)?;
    see(&mut a);
    find(&a, Volume(3));
    a.mixer_do(Key::Strip(1))?;
    assert_eq!(a.now.track, 4);
    Ok(())
}

/// A group of an older project that has to stay is named, and can be left.
#[test]
fn a_group_that_stays_has_the_same_name_everywhere() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.tcs");
    std::fs::write(&path, audio::older_tests::project("kept")?)?;
    let mut a = Studio::new(None)?;
    a.open_project(&path)?;
    a.action(Tab(Tab::Mixer))?;
    see(&mut a);
    let group = a.mixer.strips[0].group.clone();
    assert!(group.contains('1'), "{group}");
    assert!(a.mixer.strips[1].group.is_empty());
    a.perform(commands::index("view.inspect"))?;
    see(&mut a);
    let row = a.inspector.rows.iter().find(|r| r.label == "Older group");
    assert!(row.context("No row")?.value.contains('1'));
    click(&mut a, Strip(Part::Group(0)))?;
    assert!(!a.now.session.tracks[0].lane.bus);
    see(&mut a);
    assert!(a.mixer.strips[0].group.is_empty());
    Ok(())
}

/// A strip with more than there is room for says so, and all of it is reached
/// by pointer and keyboard.
#[test]
fn a_strip_with_many_sends_shows_them_in_pages() -> Result<()> {
    let mut a = mixing()?;
    for n in 0..70 {
        a.now.session.routing.add(&format!("Return {n}"))?;
    }
    keys(&mut a, "Ctrl+Home")?;
    see(&mut a);
    for _ in 0..MAX_SENDS {
        click(&mut a, Strip(Part::AddSend(0)))?;
        keys(&mut a, "Down Enter")?;
        see(&mut a);
    }
    let sends = |a: &Studio| a.now.session.tracks[0].lane.routing.sends.len();
    assert_eq!(sends(&a), MAX_SENDS);
    let before = steps(&a);
    let e = click(&mut a, Strip(Part::AddSend(0))).unwrap_err();
    assert_eq!(e.to_string(), "Up to 64 sends");
    assert_eq!(key(&mut a, "N").unwrap_err().to_string(), "Up to 64 sends");
    assert_eq!((sends(&a), steps(&a)), (MAX_SENDS, before));
    let shown = |a: &Studio| -> Vec<u16> {
        let all = a.hits.iter().filter_map(|h| match h.action {
            Strip(Part::Send(0, k)) => Some(k),
            _ => None,
        });
        all.collect()
    };
    let more = |a: &Studio| {
        a.hits.iter().find_map(|h| match h.action {
            Strip(p @ Part::More(0, true, _)) => Some(Strip(p)),
            _ => None,
        })
    };
    // The row at the end turns the pages, from the last one to the first.
    let mut seen = std::collections::BTreeSet::new();
    let first = shown(&a);
    for turn in 0..=MAX_SENDS {
        let now = shown(&a);
        assert!(!now.is_empty() && now.len() < MAX_SENDS, "{now:?}");
        assert!(turn == 0 || now != first || seen.len() == MAX_SENDS);
        seen.extend(now);
        if seen.len() == MAX_SENDS {
            break;
        }
        let row = more(&a).expect("a row for the rest");
        click(&mut a, row)?;
        see(&mut a);
    }
    assert_eq!(seen.len(), MAX_SENDS);
    assert_eq!(steps(&a), before, "Turning a page changes nothing");
    // The key that goes through the controls passes every send as well.
    a.mixer.spot = Spot::Volume;
    let mut passed = std::collections::BTreeSet::new();
    for _ in 0..MAX_SENDS + 20 {
        keys(&mut a, "Tab")?;
        see(&mut a);
        if let Spot::Send(k) = a.mixer.spot {
            assert!(shown(&a).contains(&(k as u16)), "send {k} is not in sight");
            passed.insert(k);
        }
    }
    assert_eq!(passed.len(), MAX_SENDS);
    // What is far down the list is turned like any other.
    a.mixer.spot = Spot::Send(MAX_SENDS - 1);
    keys(&mut a, "Up")?;
    let send = |a: &Studio| a.now.session.tracks[0].lane.routing.sends[MAX_SENDS - 1];
    assert!(send(&a).level > 0.5);
    let last = Param::Send(send(&a).bus);
    assert_eq!(a.mixer_focused().map(|p| p.1), Some(last));
    Ok(())
}
/// Rows that share little room say how much is out of sight, without lying on
/// each other.
#[test]
fn long_lists_fit_strips_of_every_height() -> Result<()> {
    let mut a = mixing()?;
    for n in 0..12 {
        a.now.session.routing.add(&format!("Return {n}"))?;
    }
    for _ in 0..12 {
        add_sends(&mut a.now.session, &[Lane::Track(0)])?;
    }
    for height in (420..1000).step_by(20) {
        for spot in [Spot::Volume, Spot::Send(0), Spot::Send(11), Spot::Insert(0)] {
            a.mixer.at = 0;
            a.mixer.spot = spot;
            look(&mut a, (1160, height));
            look(&mut a, (1160, height));
            let rows: Vec<Hit> = a
                .hits
                .iter()
                .filter(|h| {
                    matches!(
                        h.action,
                        Strip(
                            Part::Send(0, _)
                                | Part::Insert(0, _)
                                | Part::More(0, ..)
                                | Part::AddSend(0)
                        )
                    )
                })
                .copied()
                .collect();
            for (i, x) in rows.iter().enumerate() {
                for y in &rows[i + 1..] {
                    let apart = x.x + x.w <= y.x + 0.01
                        || y.x + y.w <= x.x + 0.01
                        || x.y + x.h <= y.y + 0.01
                        || y.y + y.h <= x.y + 0.01;
                    assert!(apart, "{x:?} and {y:?} at {height}");
                }
            }
        }
    }
    Ok(())
}
