// SPDX-License-Identifier: GPL-3.0-or-later
//! Several tracks that hear one keyboard, and what is recorded of it.
use super::{
    handplay_tests::{keys, loud, Room},
    *,
};
use crate::{
    audio::instruments::Kind,
    session::{control::Input, Track},
};

fn tracks(n: usize) -> Result<Vec<Track>> {
    (0..n).map(|i| keys(&format!("Track {i}"), Kind::Organ)).collect()
}
/// The tracks that sound once this key is down, which comes up again.
fn who(m: &mut Room, key: u8, velocity: u8) -> Result<Vec<usize>> {
    m.quiet()?;
    m.run(60)?;
    m.send(&[0x90, key, velocity]);
    m.run(20)?;
    // The windows take the meters with them whenever they look.
    m.hear(10);
    let p = m.r.a.sounding().context("nothing stands")?;
    let all = (0..m.r.a.now.session.tracks.len()).filter(|i| p.track_peak(*i) > 1e-3);
    let all = all.collect();
    m.send(&[0x80, key, 0]);
    Ok(all)
}
fn input(m: &mut Room, i: usize) -> &mut Input {
    &mut m.r.a.now.session.tracks[i].lane.midi.input
}
/// The project has been changed by hand.
fn changed(m: &mut Room) -> Result<()> {
    let base = m.r.a.now.clone();
    m.r.a.commit(base);
    m.run(20)?;
    Ok(())
}
/// Keys and velocities of all notes of a track.
fn kept(a: &Studio, i: usize) -> Result<Vec<(u8, u8)>> {
    let t = &a.now.session.tracks[i];
    let all = (0..t.lane.clips.len()).map(|j| t.content(session::takes::Place::Clip(j)));
    let all: Vec<_> = all.collect::<Result<_>>()?;
    Ok(all.iter().flat_map(|q| &q.notes).map(|n| (n.key, n.velocity)).collect())
}

#[test]
fn armed_tracks_hear_the_keys_together() -> Result<()> {
    let mut m = Room::new(tracks(4)?)?;
    assert_eq!(who(&mut m, 60, 100)?, [0]);
    m.r.a.arm(1)?;
    m.r.a.arm(2)?;
    for playing in [false, true] {
        if playing {
            m.r.a.action(Action::Play)?;
        }
        // The selected one is not recorded, so it is not heard either.
        assert_eq!(who(&mut m, 60, 100)?, [1, 2], "{playing}");
    }
    m.r.a.arm(0)?;
    assert_eq!(who(&mut m, 60, 100)?, [0, 1, 2]);
    m.r.a.action(Action::Play)?;
    for i in 0..3 {
        m.r.a.arm(i)?;
    }
    assert_eq!(who(&mut m, 60, 100)?, [0]);
    // One that always listens does so beside whatever else is heard.
    m.r.a.now.track = 3;
    m.r.a.keys_heard_step()?;
    m.r.a.now.track = 0;
    assert_eq!(who(&mut m, 60, 100)?, [0, 3]);
    m.r.a.arm(1)?;
    assert_eq!(who(&mut m, 60, 100)?, [1, 3]);
    // One that is never heard leaves no other in its place.
    m.r.a.now.track = 1;
    m.r.a.keys_heard_step()?;
    m.r.a.keys_heard_step()?;
    assert_eq!(who(&mut m, 60, 100)?, [3]);
    m.quiet()
}

/// A key that is held when its track is no longer armed sounds until it comes up.
#[test]
fn nothing_hangs_when_tracks_are_disarmed() -> Result<()> {
    let mut m = Room::new(tracks(3)?)?;
    for playing in [false, true] {
        if playing {
            m.r.a.action(Action::Play)?;
        }
        m.r.a.arm(1)?;
        m.r.a.arm(2)?;
        m.run(20)?;
        m.on(60);
        m.run(20)?;
        m.r.a.arm(1)?;
        m.r.a.arm(2)?;
        assert!(loud(&m.run(60)?) > 0.01, "{playing}: it ends with the arming");
        m.on(64);
        m.run(20)?;
        m.off(60);
        m.off(64);
        m.quiet().with_context(|| format!("playing {playing}"))?;
        assert_eq!(m.r.a.handplay.down(), 0);
    }
    Ok(())
}

#[test]
fn keys_and_velocities_decide_who_is_heard() -> Result<()> {
    let mut m = Room::new(tracks(3)?)?;
    (0..3).try_for_each(|i| m.r.a.arm(i))?;
    input(&mut m, 0).keys = Some([0, 59]);
    input(&mut m, 1).keys = Some([60, 127]);
    input(&mut m, 2).force = Some([100, 127]);
    changed(&mut m)?;
    assert_eq!(who(&mut m, 59, 90)?, [0]);
    assert_eq!(who(&mut m, 60, 90)?, [1]);
    assert_eq!(who(&mut m, 60, 100)?, [1, 2]);
    input(&mut m, 2).channel = Some(4);
    changed(&mut m)?;
    assert_eq!(who(&mut m, 59, 120)?, [0]);
    m.quiet()
}

/// What is heard on each track is what a recording writes to it, and so is what
/// is kept of a phrase afterwards.
#[test]
fn a_recording_has_what_was_heard() -> Result<()> {
    let mut m = Room::new(tracks(3)?)?;
    m.r.a.arm(0)?;
    m.r.a.arm(2)?;
    input(&mut m, 0).keys = Some([0, 59]);
    input(&mut m, 2).keys = Some([48, 127]);
    input(&mut m, 2).force = Some([1, 99]);
    changed(&mut m)?;
    let play = |m: &mut Room| -> Result<[Vec<usize>; 3]> {
        Ok([who(m, 50, 110)?, who(m, 50, 80)?, who(m, 72, 70)?])
    };
    let wanted = [vec![0], vec![0, 2], vec![2]];
    m.r.a.notes_record()?;
    assert!(m.r.a.recording(), "{}", m.r.a.status);
    assert_eq!(play(&mut m)?, wanted);
    m.r.a.notes_record()?;
    m.run(20)?;
    let is = |m: &Room| -> Result<()> {
        assert_eq!(kept(&m.r.a, 0)?, [(50, 110), (50, 80)]);
        assert_eq!(kept(&m.r.a, 1)?, []);
        assert_eq!(kept(&m.r.a, 2)?, [(50, 80), (72, 70)]);
        Ok(())
    };
    is(&m)?;
    m.r.a.action(Action::Undo)?;
    assert!(kept(&m.r.a, 0)?.is_empty() && kept(&m.r.a, 2)?.is_empty());
    // Afterwards, in one step as well.
    m.run(20)?;
    assert_eq!(play(&mut m)?, wanted);
    m.r.a.capture_phrase()?;
    is(&m)?;
    m.r.a.action(Action::Undo)?;
    assert!(kept(&m.r.a, 0)?.is_empty() && kept(&m.r.a, 2)?.is_empty());
    m.run(20)?;
    m.quiet()
}

#[test]
fn a_keyboard_is_split_around_the_last_key() -> Result<()> {
    let mut m = Room::new(tracks(3)?)?;
    assert!(m.r.a.keys_split_refusal().is_some(), "one track is no two");
    who(&mut m, 55, 100)?;
    m.r.a.arrange.tracks = vec![2, 1];
    let before = m.r.a.now.session.clone();
    m.r.a.split_keys()?;
    assert_eq!(input(&mut m, 1).keys, Some([0, 54]));
    assert_eq!(input(&mut m, 2).keys, Some([55, 127]));
    assert_eq!(m.r.a.armed_tracks(), [1, 2]);
    assert_eq!(who(&mut m, 54, 100)?, [1]);
    assert_eq!(who(&mut m, 55, 100)?, [2]);
    assert_eq!(m.r.a.keys_whole_refusal(), None);
    m.r.a.whole_keys()?;
    assert_eq!(who(&mut m, 54, 100)?, [1, 2]);
    assert!(m.r.a.whole_keys().is_err() && m.r.a.keys_whole_refusal().is_some());
    m.r.a.action(Action::Undo)?;
    m.r.a.action(Action::Undo)?;
    let inputs = |s: &Session| s.tracks.iter().map(|t| t.lane.midi.input.clone()).collect::<Vec<_>>();
    assert!(inputs(&m.r.a.now.session) == inputs(&before), "two steps");
    for id in ["midi.split", "midi.whole"] {
        // They move no cable and start nothing that is not played.
        assert!(control::net::host::allowed(id), "{id}");
    }
    m.run(20)?;
    m.quiet()
}

/// The page of a track sets its part, never the wrong way round.
#[test]
fn the_page_sets_the_part_of_a_track() -> Result<()> {
    let mut a = Studio::from_session(
        Session {
            tracks: tracks(1)?,
            master: 1.,
            ..Session::default()
        },
        "Part".into(),
    );
    a.open_control(control::pages::Kind::Track)?;
    let turn = |a: &mut Studio, label: &str, d: i32| -> Result<String> {
        a.refresh_tools(740.);
        let at = |a: &Studio| {
            let mut all = a.panel.tools.iter();
            all.position(|t| t.group == "Keys it takes" && t.label == label)
        };
        let i = at(a).with_context(|| format!("no {label}"))?;
        a.adjust(i, d)?;
        a.refresh_tools(740.);
        Ok(a.panel.tools[at(a).unwrap()].value.clone())
    };
    assert_eq!(turn(&mut a, "Lowest key", 48)?, "C3");
    assert_eq!(turn(&mut a, "Highest key", -127)?, "C3");
    assert_eq!(turn(&mut a, "Softest", 9)?, "10");
    assert_eq!(turn(&mut a, "Loudest", -7)?, "120");
    let of = |a: &Studio| a.now.session.tracks[0].lane.midi.input.clone();
    assert_eq!((of(&a).keys, of(&a).force), (Some([48, 48]), Some([10, 120])));
    turn(&mut a, "Lowest key", -60)?;
    turn(&mut a, "Highest key", 127)?;
    turn(&mut a, "Softest", -20)?;
    turn(&mut a, "Loudest", 20)?;
    assert_eq!(of(&a), Input::default(), "nothing is left of it in the file");
    Ok(())
}

/// A note of the project that is listened to sounds on the selected track,
/// whoever hears the keys.
#[test]
fn what_is_listened_to_sounds_on_its_own_track() -> Result<()> {
    let mut m = Room::new(tracks(2)?)?;
    m.r.a.arm(1)?;
    input(&mut m, 0).keys = Some([0, 1]);
    changed(&mut m)?;
    m.r.a.midi.heard = Some(Instant::now());
    assert!(m.r.a.hand_answers_here());
    m.run(20)?;
    let note = |velocity| LiveMidi::On {
        channel: 15,
        key: 64,
        velocity,
    };
    assert!(m.r.a.hand_sample(note(100)));
    m.run(20)?;
    m.hear(10);
    let p = m.r.a.sounding().context("nothing stands")?;
    assert!(p.track_peak(0) > 1e-3 && p.track_peak(1) < 1e-3);
    assert!(m.r.a.hand_sample(note(0)));
    m.quiet()
}
