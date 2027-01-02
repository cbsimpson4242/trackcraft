// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pointer and the selection commands select, and the inspector over
//! things that differ: a typed value is for all, a typed amount for each.
use super::super::{inspector::Field, shell_tests::*, *};
use super::select::Choice;
use super::tests::*;

/// Select without a step, and without a change of the project.
fn pick(a: &mut Studio, keys: &str) -> Result<()> {
    nothing(a, keys, |a| key(a, keys))
}
fn name(a: &mut Studio, (i, j): (usize, usize), name: &str, color: u32) {
    let c = &mut a.now.session.tracks[i].lane.clips[j];
    c.set_cue(|c| (c.name, c.color) = (name.into(), color));
}
fn chosen(a: &Studio) -> Vec<(u32, u8)> {
    let r = &a.midi.roll;
    let on = (0..r.notes().len()).filter(|i| r.picked(*i));
    on.map(|i| (r.notes()[i].tick, r.notes()[i].key)).collect()
}
fn in_notes(clips: &[(usize, usize)]) -> Result<Studio> {
    let mut a = studio()?;
    (a.now.track, a.now.clip) = clips[0];
    a.pick_clips(clips.to_vec());
    if clips.len() > 1 {
        key(&mut a, "Ctrl+4")?;
    }
    a.action(Tab(Tab::Notes))?;
    a.arrange.focus = false;
    see(&mut a);
    Ok(a)
}

#[test]
fn clips_are_selected_by_what_is_selected() -> Result<()> {
    let mut a = studio()?;
    let all = [(KEYS, 0), (KEYS, 1), (BASS, 0), (SOUND, 0), (HITS, 0)];
    a.pick_clips(vec![(KEYS, 1)]);
    pick(&mut a, "Shift+6")?;
    assert_eq!(a.picked(), all[..2]);
    // Several tracks at once, and those of a track that is selected itself.
    a.pick_clips(vec![(KEYS, 1), (BASS, 0)]);
    pick(&mut a, "Shift+6")?;
    assert_eq!(a.picked(), all[..3]);
    a.pick_tracks(vec![BASS, SOUND]);
    pick(&mut a, "Shift+6")?;
    assert_eq!(a.picked(), all[2..4]);
    // On from the first selected clip, or from the playhead.
    a.pick_clips(vec![(KEYS, 1)]);
    pick(&mut a, "Ctrl+Shift+6")?;
    assert_eq!(a.picked(), [(KEYS, 1)]);
    a.pick_tracks(vec![KEYS]);
    a.cursor = BEAT;
    pick(&mut a, "Ctrl+Shift+6")?;
    assert_eq!(a.picked(), [(KEYS, 1)]);
    a.pick_tracks(vec![BASS]);
    assert_eq!(a.select_refusal(Choice::ToEnd), Some("No clips there"));
    assert!(key(&mut a, "Ctrl+Shift+6").is_err());
    // The others, and back.
    a.pick_clips(vec![(KEYS, 0), (SOUND, 0)]);
    pick(&mut a, "Shift+5")?;
    assert_eq!(a.picked(), [(KEYS, 1), (BASS, 0), (HITS, 0)]);
    pick(&mut a, "Shift+5")?;
    assert_eq!(a.picked(), [(KEYS, 0), (SOUND, 0)]);
    a.pick_clips(all.to_vec());
    assert!(key(&mut a, "Shift+5").is_err());
    // A name of its own, or that of the track.
    name(&mut a, (KEYS, 1), "Hook", 0);
    name(&mut a, (SOUND, 0), "Hook", 7);
    a.pick_clips(vec![(KEYS, 1)]);
    pick(&mut a, "Shift+4")?;
    assert_eq!(a.picked(), [(KEYS, 1), (SOUND, 0)]);
    name(&mut a, (HITS, 0), "Bass", 7);
    a.pick_clips(vec![(BASS, 0)]);
    pick(&mut a, "Shift+4")?;
    assert_eq!(a.picked(), [(BASS, 0), (HITS, 0)]);
    // A colour of its own, or that of the track.
    pick(&mut a, "Ctrl+Shift+4")?;
    assert_eq!(a.picked(), [(BASS, 0), (SOUND, 0), (HITS, 0)]);
    a.now.session.tracks[KEYS].lane.look.color = 7;
    a.pick_clips(vec![(HITS, 0)]);
    pick(&mut a, "Ctrl+Shift+4")?;
    assert_eq!(a.picked(), [(KEYS, 0), (KEYS, 1), (SOUND, 0), (HITS, 0)]);
    Ok(())
}

#[test]
fn the_pointer_selects_clips_and_notes() -> Result<()> {
    let mut a = studio()?;
    let clip = |i, j| Action::Clip(i, j);
    nothing(&mut a, "clicks", |a| click(a, clip(KEYS, 0)))?;
    assert_eq!(a.picked(), [(KEYS, 0)]);
    hold(&mut a, "Ctrl");
    click(&mut a, clip(SOUND, 0))?;
    assert_eq!(a.picked(), [(KEYS, 0), (SOUND, 0)]);
    click(&mut a, clip(KEYS, 0))?;
    assert_eq!(a.picked(), [(SOUND, 0)]);
    hold(&mut a, "");
    // A band over two rows, and Shift adds another to it.
    nothing(&mut a, "band", |a| drawn(a, "", (5 * BAR, 0), (BAR / 2, 1)))?;
    assert_eq!(a.picked(), [(KEYS, 0), (KEYS, 1), (BASS, 0)]);
    nothing(&mut a, "more", |a| {
        drawn(a, "Shift", (5 * BAR, 2), (BAR, 2))
    })?;
    assert_eq!(a.picked(), [(KEYS, 0), (KEYS, 1), (BASS, 0), (SOUND, 0)]);
    // Tab goes on in time.
    pick(&mut a, "Esc")?;
    (a.now.track, a.now.clip) = (KEYS, 0);
    pick(&mut a, "Tab")?;
    assert_eq!(a.picked(), [(KEYS, 1)]);
    pick(&mut a, "Shift+Tab")?;
    assert_eq!(a.picked(), [(KEYS, 0)]);
    Ok(())
}

#[test]
fn notes_are_selected_by_pitch_and_by_place() -> Result<()> {
    let mut a = in_notes(&[(KEYS, 0), (KEYS, 1), (BASS, 0)])?;
    a.now.session.lay_notes(
        SOUND.min(BASS),
        4 * BAR,
        5 * BAR,
        vec![note(0, 72, 240), note(480, 48, 240)],
    )?;
    a.pick_clips(vec![(KEYS, 0), (KEYS, 1), (BASS, 0), (BASS, 1)]);
    see(&mut a);
    assert!(a.layered(), "{}", a.status);
    a.midi.roll.pick_set(vec![]);
    // Tab goes through the notes of all clips in time.
    let mut seen = vec![];
    a.midi.roll.cursor = (0, 0);
    for _ in 0..3 {
        pick(&mut a, "Tab")?;
        seen.extend(chosen(&a));
    }
    assert!(seen.is_sorted() && seen.len() == 3, "{seen:?}");
    // The same key on both tracks: one is on the bass.
    let at = |a: &Studio, tick, key| {
        let all = a.midi.roll.notes();
        all.iter().position(|n| (n.tick, n.key) == (tick, key))
    };
    let whole = a.midi.roll.notes().len();
    let one = |a: &mut Studio, tick, k| {
        let i = at(a, tick, k).unwrap_or_else(|| panic!("no note {k} at {tick}"));
        let picked = (0..whole).map(|n| n == i).collect();
        a.midi.roll.pick_set(picked);
    };
    one(&mut a, 2 * session::BAR, 72);
    pick(&mut a, "Shift+4")?;
    let bar = session::BAR;
    assert_eq!(chosen(&a), [(2 * bar, 72), (4 * bar, 72)]);
    // In every octave there are more: 60, 48 and 36.
    pick(&mut a, "Ctrl+Shift+4")?;
    let same = [
        (0, 36),
        (0, 60),
        (2 * bar, 72),
        (4 * bar, 72),
        (4 * bar + 480, 48),
    ];
    assert_eq!(chosen(&a), same);
    pick(&mut a, "Shift+5")?;
    assert_eq!(chosen(&a).len(), whole - same.len());
    assert!(chosen(&a).iter().all(|n| n.1 % 12 != 0));
    // From the first one on, in all clips.
    one(&mut a, 2 * bar + 480, 74);
    pick(&mut a, "Ctrl+Shift+6")?;
    let late = [(2 * bar + 480, 74), (4 * bar, 72), (4 * bar + 480, 48)];
    assert_eq!(chosen(&a), late);
    // All of the track of the active clip.
    (a.now.track, a.now.clip) = (KEYS, 0);
    see(&mut a);
    pick(&mut a, "Shift+6")?;
    let keys: Vec<u8> = chosen(&a).iter().map(|n| n.1).collect();
    assert_eq!(keys, [60, 62, 64, 65, 72, 74]);
    pick(&mut a, "Ctrl+A")?;
    assert!(key(&mut a, "Shift+5").is_err(), "nothing is left");
    // What is done then reaches exactly these.
    one(&mut a, 0, 60);
    pick(&mut a, "Ctrl+Shift+4")?;
    once(&mut a, "up", |a| key(a, "Ctrl+Up").and(a.key_up(None)))?;
    assert_eq!(heard(&a, BASS)[0], (0., 37));
    assert_eq!(heard(&a, BASS)[1], (1., 38));
    Ok(())
}

#[test]
fn events_and_points_are_selected_in_the_same_way() -> Result<()> {
    let mut a = studio()?;
    a.pick_clips(vec![(HITS, 0)]);
    (a.now.track, a.now.clip) = (HITS, 0);
    a.action(Tab(Tab::Notes))?;
    a.arrange.focus = false;
    settle(&mut a);
    assert!(a.events_shown());
    key(&mut a, "Tab")?;
    key(&mut a, "Tab")?;
    let one = a.event_desk().picks.clone();
    assert_eq!(one, [1]);
    pick(&mut a, "Ctrl+Shift+6")?;
    assert_eq!(a.event_desk().picks, (1..8).collect::<Vec<_>>());
    pick(&mut a, "Shift+5")?;
    assert_eq!(a.event_desk().picks, [0]);
    // None of them has a name yet.
    pick(&mut a, "Shift+4")?;
    assert_eq!(a.event_desk().picks.len(), 8);
    pick(&mut a, "Shift+6")?;
    assert_eq!(a.event_desk().picks.len(), 8);
    assert!(key(&mut a, "Shift+5").is_err());

    // Points of a curve.
    a.action(Tab(Tab::Tools(10)))?;
    a.arrange.focus = false;
    see(&mut a);
    for at in [0, BAR, 2 * BAR, 3 * BAR] {
        a.cursor = at;
        a.curve_key(envelope::Key::Insert, false)?;
    }
    a.envelope.selected = vec![BAR];
    pick(&mut a, "Ctrl+Shift+6")?;
    assert_eq!(a.envelope.selected, [BAR, 2 * BAR, 3 * BAR]);
    pick(&mut a, "Shift+5")?;
    assert_eq!(a.envelope.selected, [0]);
    pick(&mut a, "Shift+6")?;
    assert_eq!(a.envelope.selected.len(), 4);
    Ok(())
}

fn row(a: &Studio, f: Field) -> (String, bool) {
    let r = a.inspector.rows.iter().find(|r| r.field == f);
    let r = r.unwrap_or_else(|| panic!("no row for {f:?}"));
    (r.value.clone(), r.mixed)
}
/// Type into a row of the inspector, and end with a key.
fn typed(a: &mut Studio, f: Field, text: &str, end: &str) -> Result<()> {
    a.arrange.focus = false;
    a.inspector.focus = true;
    see(a);
    a.inspector.at = a.inspector.rows.iter().position(|r| r.field == f).unwrap();
    key(a, "T")?;
    ensure!(!row(a, f).1 || a.desk.entry.as_ref().unwrap().text.is_empty());
    a.type_text(text)?;
    let done = key(a, end);
    if done.is_err() {
        key(a, "Esc")?;
    }
    see(a);
    done
}

#[test]
fn a_typed_amount_is_added_to_what_each_clip_has() -> Result<()> {
    let mut a = studio()?;
    let two = [(KEYS, 0), (KEYS, 1)];
    a.now.session.tracks[KEYS].lane.clips[0].level.gain = 0.5;
    a.pick_clips(two.to_vec());
    see(&mut a);
    let gain = |a: &Studio, j: usize| {
        let g = a.now.session.tracks[KEYS].lane.clips[j].level.gain;
        (200. * g.log10()).round() / 10.
    };
    assert!(row(&a, Field::Gain).1 && row(&a, Field::Start).1);
    assert!(!row(&a, Field::Length).1);
    once(&mut a, "gain", |a| {
        typed(a, Field::Gain, "-3", "Ctrl+Enter")
    })?;
    assert_eq!((gain(&a, 0), gain(&a, 1)), (-9., -3.));
    once(&mut a, "all", |a| typed(a, Field::Gain, "-3", "Enter"))?;
    assert_eq!((gain(&a, 0), gain(&a, 1)), (-3., -3.));
    assert!(!row(&a, Field::Gain).1);
    // Both move by as much, and end by as much earlier.
    once(&mut a, "start", |a| {
        typed(a, Field::Start, "1 bar", "Ctrl+Enter")
    })?;
    assert_eq!(spans(&a, KEYS), [(BAR, 2 * BAR), (3 * BAR, 4 * BAR)]);
    once(&mut a, "length", |a| {
        typed(a, Field::Length, "-1", "Ctrl+Enter")
    })?;
    let short = [(BAR, 2 * BAR - BEAT), (3 * BAR, 4 * BAR - BEAT)];
    assert_eq!(spans(&a, KEYS), short);
    once(&mut a, "fade", |a| {
        typed(a, Field::FadeIn, "10 ms", "Ctrl+Enter")
    })?;
    assert_eq!(row(&a, Field::FadeIn), ("10 ms".into(), false));
    // What has no amount says so, and a wrong unit changes nothing.
    let refused = |a: &mut Studio, f, text| {
        nothing(a, text, |a| {
            assert!(typed(a, f, text, "Ctrl+Enter").is_err(), "{text}");
            Ok(())
        })
    };
    refused(&mut a, Field::Length, "2 apples")?;
    refused(&mut a, Field::Gain, "")?;
    // Elsewhere the key is like Enter.
    once(&mut a, "name", |a| {
        typed(a, Field::ClipName, "Both", "Ctrl+Enter")
    })?;
    assert_eq!(row(&a, Field::ClipName), ("Both".into(), false));
    Ok(())
}

#[test]
fn a_typed_amount_is_added_to_notes_of_several_clips() -> Result<()> {
    let mut a = in_notes(&[(KEYS, 0), (BASS, 0)])?;
    a.midi.roll.pick_set(vec![true; 7]);
    see(&mut a);
    assert!(row(&a, Field::Pitch).1 && !row(&a, Field::Velocity).1);
    let keys = |a: &Studio, i| heard(a, i).iter().map(|n| n.1).collect::<Vec<_>>();
    once(&mut a, "octave", |a| {
        typed(a, Field::Pitch, "1 octave", "Ctrl+Enter")
    })?;
    assert_eq!(keys(&a, KEYS)[..4], [72, 74, 76, 77]);
    assert_eq!(keys(&a, BASS), [48, 50, 52]);
    once(&mut a, "later", |a| {
        typed(a, Field::At, "0.5 beats", "Ctrl+Enter")
    })?;
    assert_eq!(heard(&a, BASS)[0], (0.5, 48));
    once(&mut a, "softer", |a| {
        typed(a, Field::Velocity, "50 %", "Ctrl+Enter")
    })?;
    assert_eq!(row(&a, Field::Velocity).0, "50");
    once(&mut a, "one key", |a| typed(a, Field::Pitch, "C3", "Enter"))?;
    assert_eq!(keys(&a, BASS), [48; 3]);
    assert!(!row(&a, Field::Pitch).1);
    Ok(())
}

#[test]
fn the_field_for_an_amount_is_drawn_everywhere() -> Result<()> {
    let mut a = studio()?;
    a.now.session.tracks[KEYS].lane.clips[0].level.gain = 0.5;
    a.pick_clips(vec![(KEYS, 0), (KEYS, 1)]);
    let mut poor = all_looks(&mut a, "mixed");
    a.inspector.at = a
        .inspector
        .rows
        .iter()
        .position(|r| r.field == Field::Gain)
        .unwrap();
    a.inspector.focus = true;
    key(&mut a, "T")?;
    poor.extend(all_looks(&mut a, "typing"));
    a.type_text("-3")?;
    // The button does what the key does.
    look_at(&mut a, SIZES[1], 1.);
    let h = find(&a, Action::Overlay(crate::bridge::Spot::Choice(2)));
    let (x, y) = middle(h);
    a.press(x, y)?;
    a.release()?;
    let gain = a.now.session.tracks[KEYS].lane.clips[1].level.gain;
    assert!((gain - 0.708).abs() < 0.001);
    assert!(poor.is_empty(), "{poor:#?}");
    Ok(())
}
