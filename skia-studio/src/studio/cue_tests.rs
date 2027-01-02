// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::{mixer::Part, shell_tests::*};
use super::*;
use crate::audio::{routing::Master, simulated::Output};
use inspector::Field;
use layout::Kind as Layout;

/// A mixer with a bus behind five tracks.
fn mixing() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks.truncate(5);
    a.now.session.routing.add("Echo")?;
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    Ok(a)
}
fn cues(a: &Studio) -> Vec<bool> {
    let s = &a.now.session;
    let tracks = s.tracks.iter().map(|t| t.lane.routing.cue);
    tracks
        .chain(s.routing.buses.iter().map(|b| b.cue))
        .collect()
}
fn master(a: &Studio) -> &Master {
    &a.now.session.routing.master
}
fn play(a: &mut Studio) -> Result<Output> {
    (a.looping, a.cursor) = (false, 0);
    let (p, out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.play = Some(p);
    a.live.base = Some(a.now.session.clone());
    Ok(out)
}
fn row(a: &Studio, f: Field) -> &inspector::Row {
    let r = a.inspector.rows.iter().find(|r| r.field == f);
    r.unwrap_or_else(|| panic!("no row for {f:?}"))
}
fn focus(a: &mut Studio, f: Field) {
    see(a);
    (a.inspector.focus, a.arrange.focus) = (true, false);
    a.inspector.at = a.inspector.rows.iter().position(|r| r.field == f).unwrap();
}

#[test]
fn strips_go_on_the_cue_by_pointer_and_keys() -> Result<()> {
    let mut a = mixing()?;
    let n = steps(&a);
    click(&mut a, Strip(Part::Cue(1)))?;
    assert_eq!(cues(&a), [false, true, false, false, false, false]);
    // The mixer's own key, and the one for everywhere.
    keys(&mut a, "Right C Right Ctrl+Shift+H")?;
    assert_eq!(cues(&a), [false, true, true, true, false, false]);
    click(&mut a, Strip(Part::Cue(5)))?;
    assert!(cues(&a)[5]);
    assert_eq!(steps(&a), n + 4);
    // Solos are another thing altogether.
    assert!(a.now.session.tracks.iter().all(|t| !t.lane.solo));
    see(&mut a);
    let h = middle(find(&a, Strip(Part::Cue(0))));
    a.secondary(h.0, h.1)?;
    assert!(!a.cued());
    assert!(a.cues_clear().is_err());
    keys(&mut a, "Ctrl+Z")?;
    assert_eq!(cues(&a).iter().filter(|c| **c).count(), 4);
    // Several tracks at once follow the first.
    a.pick_tracks(vec![0, 1]);
    see(&mut a);
    a.cue_here()?;
    assert_eq!(cues(&a)[..2], [true, true]);
    Ok(())
}
#[test]
fn sides_and_the_crossfader_are_set_in_the_mixer() -> Result<()> {
    let mut a = mixing()?;
    let side = |a: &Studio, i: usize| a.now.session.tracks[i].lane.routing.side;
    click(&mut a, Strip(Part::Side(0)))?;
    go_on(&mut a)?;
    assert_eq!(side(&a, 0), Some(Side::A));
    keys(&mut a, "X")?;
    assert_eq!(side(&a, 0), Some(Side::B));
    keys(&mut a, "Alt+X Shift+X")?;
    assert_eq!(side(&a, 0), Some(Side::B));
    see(&mut a);
    let h = middle(find(&a, Strip(Part::Side(0))));
    a.secondary(h.0, h.1)?;
    assert_eq!(side(&a, 0), Some(Side::A));
    // The crossfader is on the master strip, and moves from everywhere.
    keys(&mut a, "Ctrl+Shift+,")?;
    assert!((master(&a).fade - 0.45).abs() < 1e-6);
    assert!(a.status.contains("10 A"), "{}", a.status);
    keys(&mut a, "Ctrl+Shift+. Ctrl+Shift+.")?;
    assert!((master(&a).fade - 0.55).abs() < 1e-6);
    keys(&mut a, "Ctrl+Shift+/")?;
    assert_eq!(master(&a).fade, 0.5);
    see(&mut a);
    let h = find(&a, Strip(Part::Desk(0)));
    let (x, y) = middle(h);
    let n = steps(&a);
    drag(&mut a, (x, y), (x + h.w, y))?;
    assert_eq!((master(&a).fade, steps(&a)), (1., n + 1));
    see(&mut a);
    a.secondary(x, y)?;
    assert_eq!(master(&a).fade, 0.5);
    // Tab goes round all that the master has, Up and Down turn it.
    keys(&mut a, "Ctrl+End")?;
    let mut seen = vec![];
    for _ in 0..12 {
        keys(&mut a, "Tab")?;
        seen.push(a.mixer.spot);
        if a.mixer.spot == mixer::Spot::Law {
            keys(&mut a, "Up")?;
            assert_eq!(master(&a).law, Law::Linear);
            keys(&mut a, "Down")?;
        }
        if a.mixer.spot == mixer::Spot::Desk(2) {
            keys(&mut a, "Up")?;
            assert!(master(&a).blend > 0.5);
            keys(&mut a, "0")?;
        }
    }
    for spot in [0, 1, 2].map(mixer::Spot::Desk) {
        assert!(seen.contains(&spot), "{seen:?}");
    }
    assert!(seen.contains(&mixer::Spot::Law));
    assert!(master(&a).is_default());
    click(&mut a, Strip(Part::Law))?;
    go_on(&mut a)?;
    assert_eq!(master(&a).law, Law::Linear);
    Ok(())
}
#[test]
fn the_inspector_has_cue_side_and_the_master() -> Result<()> {
    let mut a = mixing()?;
    a.pick_tracks(vec![0, 2]);
    focus(&mut a, Field::Cue);
    keys(&mut a, "Enter")?;
    assert_eq!(cues(&a)[..3], [true, false, true]);
    focus(&mut a, Field::Side);
    keys(&mut a, "Enter")?;
    go_on(&mut a)?;
    see(&mut a);
    assert_eq!(row(&a, Field::Side).value, "A");
    let sides = |a: &Studio| {
        let all = a.now.session.tracks.iter();
        all.map(|t| t.lane.routing.side).collect::<Vec<_>>()
    };
    assert_eq!(sides(&a)[..3], [Some(Side::A), None, Some(Side::A)]);
    // A place is typed as it reads.
    for (text, want) in [("30 B", 0.65), ("a", 0.), ("centre", 0.5), ("100 A", 0.)] {
        focus(&mut a, Field::Desk(0));
        key(&mut a, "T")?;
        a.type_text(text)?;
        key(&mut a, "Enter")?;
        assert!((master(&a).fade - want).abs() < 1e-6, "{text}");
    }
    Ok(())
}
#[test]
fn the_page_has_a_row_for_everything() -> Result<()> {
    let mut a = mixing()?;
    keys(&mut a, "Ctrl+Shift+F10")?;
    a.refresh_tools(740.);
    assert_eq!(a.sheet(), Some(controls::Sheet::Cue));
    let at = |a: &Studio, label: &str| {
        let mut all = a.panel.tools.iter();
        all.position(|t| t.label == label).unwrap()
    };
    let mut turn = |label: &str, d: i32| -> Result<String> {
        a.refresh_tools(740.);
        a.adjust(at(&a, label), d)?;
        a.refresh_tools(740.);
        Ok(a.panel.tools[at(&a, label)].value.clone())
    };
    assert_eq!(turn("Position", -1)?, "10 A");
    assert_eq!(turn("Curve", 1)?, "Linear");
    assert_eq!(turn("Side of track", -1)?, "B");
    assert_eq!(turn("Track on cue", 1)?, "On");
    assert_eq!(turn("Level", -1)?, "-1.0 dB");
    assert_eq!(turn("Mix", 1)?, "55% cue");
    assert_eq!(turn("Metronome", 1)?, "Cue");
    assert_eq!(turn("Solo cues", 1)?, "On");
    assert_eq!(turn("Late effects", 1)?, "Left out");
    assert_eq!(turn("Late effects", -1)?, "Played");
    turn("Centre", 1)?;
    turn("Clear cues", 1)?;
    a.refresh_tools(740.);
    a.adjust(at(&a, "Back to session"), 1)?;
    assert_eq!(a.sheet(), Some(controls::Sheet::Session));
    assert!(!a.cued() && a.now.session.routing.master.fade == 0.5);
    Ok(())
}
#[test]
fn solo_buttons_cue_where_they_are_told_to() -> Result<()> {
    let mut a = mixing()?;
    a.solo_cues()?;
    click(&mut a, Solo(1))?;
    click(&mut a, Strip(Part::Select(2)))?;
    keys(&mut a, "O")?;
    assert!(a.now.session.tracks.iter().all(|t| !t.lane.solo));
    assert_eq!(cues(&a)[..3], [false, true, true]);
    assert!(a.solo_lit(false, true) && !a.solo_lit(false, false));
    a.solo_cues()?;
    assert!(!a.solo_lit(false, true));
    keys(&mut a, "O")?;
    assert!(a.now.session.tracks[2].lane.solo && cues(&a)[2]);
    Ok(())
}
#[test]
fn where_the_cue_goes_is_kept_with_the_program() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings/listening.json");
    let mut a = Studio::new(None)?;
    a.load_listening(Some(path.clone()));
    assert_eq!((a.phones.beat, a.phones.solo), (Beat::Main, false));
    a.beat_step(1)?;
    a.solo_cues()?;
    a.late_step()?;
    let mut b = Studio::new(None)?;
    b.load_listening(Some(path.clone()));
    assert_eq!((b.phones.beat, b.phones.solo), (Beat::Cue, true));
    assert!(b.phones.lean);
    // Nothing of it is in the project.
    assert!(!a.dirty());
    // Another tab goes on with the same.
    a.action(New)?;
    assert_eq!((a.phones.beat, a.phones.solo), (Beat::Cue, true));
    assert!(a.phones.lean);
    a.solo_cues()?;
    a.late_step()?;
    b.load_listening(Some(path.clone()));
    assert!(!b.phones.solo && !b.phones.lean);
    // What cannot be read counts as not set.
    for bad in ["{", "[]", r#"{"outputs": 4, "metronome": "x", "solo": 3}"#] {
        std::fs::write(&path, bad)?;
        b.load_listening(Some(path.clone()));
        assert_eq!(b.cue_jack(), None);
        assert_eq!((b.phones.beat, b.phones.solo), (Beat::Main, false));
    }
    std::fs::write(&path, r#"{"outputs": 5}"#)?;
    b.load_audio(Some(path.with_file_name("audio.json")));
    b.load_listening(Some(path.clone()));
    assert_eq!(b.cue_jack(), Some(Jack::Pair(4)));
    // That is kept with the audio device from now on, and only there.
    assert!(!std::fs::read_to_string(&path)?.contains("outputs"));
    let mut c = Studio::new(None)?;
    c.load_audio(Some(path.with_file_name("audio.json")));
    c.load_listening(Some(path.clone()));
    assert_eq!(c.cue_jack(), Some(Jack::Pair(4)));
    // A choice that was made on the audio page stands.
    std::fs::write(&path, r#"{"outputs": 7}"#)?;
    c.load_listening(Some(path));
    assert_eq!(c.cue_jack(), Some(Jack::Pair(4)));
    Ok(())
}
/// The controls act on what plays, without another mix.
#[test]
fn cueing_is_heard_at_once() -> Result<()> {
    let mut a = mixing()?;
    let quiet = |s: &mut Session| s.tracks.iter_mut().for_each(|t| t.lane.mute = true);
    quiet(&mut a.now.session);
    let mut out = play(&mut a)?;
    let loud = |out: &mut Output| {
        let mut all = vec![];
        for _ in 0..60 {
            all.extend(out.play(512, Instant::now()));
        }
        // The queue still holds what was there before.
        all[16_384..].iter().fold(0f32, |a, x| a.max(x.abs()))
    };
    assert_eq!(loud(&mut out), 0.);
    keys(&mut a, "Ctrl+Shift+H")?;
    assert!(loud(&mut out) > 0.01);
    a.desk_set(&Param::CueLevel, 0.)?;
    assert!(loud(&mut out) < 1e-6);
    a.desk_set(&Param::CueLevel, 1.)?;
    a.desk_set(&Param::CueMix, 0.)?;
    assert!(loud(&mut out) < 1e-6);
    Ok(())
}
#[test]
fn the_crossfader_is_automated_modulated_and_on_a_remote_page() -> Result<()> {
    use crate::audio::modulation as sway;
    let mut a = mixing()?;
    a.now.session.tracks[0].lane.routing.side = Some(Side::A);
    // The focus on it is what the automation and learning keys work on.
    keys(&mut a, "Ctrl+End")?;
    a.mixer.spot = mixer::Spot::Desk(0);
    let found = a.focused_parameter().context("nothing has the focus")?;
    assert_eq!(found, (Owner::PROJECT, Param::Crossfade));
    assert_eq!(a.sway_owner(), Some(Owner::PROJECT));
    let s = &mut a.now.session;
    let targets = auto::list(s, Owner::PROJECT);
    for p in Master::PARAMS {
        assert!(targets.contains(&p), "{p:?}");
        auto::write(s, Owner::PROJECT, &p, 0.25)?;
        assert!((auto::read(s, Owner::PROJECT, &p).unwrap() - 0.25).abs() < 1e-6);
    }
    let all = sway::all_mut(s, Owner::PROJECT).context("no modulators")?;
    let id = all.add(sway::Modulator::new(sway::Kind::Lfo, sway::Home::Track))?;
    sway::assign(s, Owner::PROJECT, id, 0, &Param::Crossfade, 0.5)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("master.tcs");
    s.save(&path, false)?;
    let open = Session::open(&path)?;
    assert!(open.routing.master == s.routing.master);
    // It moves by itself now.
    let own = render(&open)?;
    let mut still = open.clone();
    still.routing.master.modulation = Default::default();
    assert!(own != render(&still)?);
    Ok(())
}
