// SPDX-License-Identifier: GPL-3.0-or-later
//! Every way to colour notes, on clips whose colours are known.
use super::super::{shell_tests::*, tools::tests::*};
use super::*;
use crate::{
    audio::instruments::{self, Patch},
    session::{rig, Sequence},
    theme::{self, Theme},
};

fn loud(n: Note, velocity: u8) -> Note {
    Note { velocity, ..n }
}
fn on(seq: Sequence) -> Track {
    session::sequence_track("One".into(), seq, Voice::Saw, 0, &[]).unwrap()
}
fn sort(tint: Tint, t: &Track, key: u8, velocity: u8) -> Option<u16> {
    Ink::new(tint, Some(t), RED).sort(&loud(note(0, key, 480), velocity))
}
fn name(tint: Tint, t: &Track, key: u8, velocity: u8) -> String {
    Ink::new(tint, Some(t), RED).name(&loud(note(0, key, 480), velocity))
}

#[test]
fn a_channel_is_where_the_notes_go_out() {
    let mut t = on(Sequence::new(120, 1));
    assert_eq!(sort(Tint::Channel, &t, 60, 100), Some(0));
    assert_eq!(name(Tint::Channel, &t, 60, 100), "Channel 1");
    // An effect sends them to another one, and one behind it only takes that.
    let to = |from, to| Device::new(Kind::ChannelMap).with(0, from).with(1, to);
    let chain = |t: &mut Track, all| t.lane.sequence.as_mut().unwrap().fx.0 = all;
    chain(&mut t, vec![to(0, 5), to(3, 9), to(5, 7)]);
    assert_eq!(name(Tint::Channel, &t, 60, 100), "Channel 7");
    let mut off = to(0, 5);
    off.on = false;
    chain(&mut t, vec![off]);
    assert_eq!(sort(Tint::Channel, &t, 60, 100), Some(0));
    // Layers of note effects: each sends its own keys.
    let layer = |low, high, channel| {
        let mut l = Device::new(Kind::Layer)
            .with(layer::LOW, low)
            .with(layer::HIGH, high);
        l.inside_mut().unwrap().push(to(0, channel));
        l
    };
    let mut all = Device::new(Kind::Layers);
    *all.inside_mut().unwrap() = vec![layer(0, 59, 2), layer(60, 127, 3)];
    chain(&mut t, vec![all]);
    assert_eq!(sort(Tint::Channel, &t, 40, 100), Some(1));
    assert_eq!(sort(Tint::Channel, &t, 60, 100), Some(2));
    assert_eq!(sort(Tint::Layer, &t, 60, 100), Some(1));
    assert_eq!(name(Tint::Layer, &t, 60, 100), "Layer 2");
    // Gear outside gets everything on the channel of the track.
    t.lane.midi.output = Some(control::Output {
        channel: 9,
        ..Default::default()
    });
    assert_eq!(name(Tint::Channel, &t, 60, 100), "Channel 10");
}

#[test]
fn a_layer_or_pad_is_the_one_that_the_note_plays() {
    // No layers at all, and none that takes the note.
    let mut t = on(Sequence::new(120, 1));
    assert_eq!(sort(Tint::Layer, &t, 60, 100), None);
    assert_eq!(name(Tint::Layer, &t, 60, 100), "No layer");
    let mut r = rig::Rig::new(rig::Kind::Layers);
    for (called, bounds) in [("Low", [0, 59, 1, 127]), ("", [60, 90, 64, 127])] {
        let id = r.add(session::Lane::cell(called.into()));
        r.cell_mut(id).unwrap().bounds = bounds;
    }
    t.lane.rig = Some(Box::new(r));
    assert_eq!(name(Tint::Layer, &t, 40, 100), "Low");
    assert_eq!(name(Tint::Layer, &t, 60, 100), "Layer 2");
    assert_eq!(name(Tint::Layer, &t, 60, 30), "No layer");
    // Pads have their own names.
    let mut seq = Sequence::new(120, 1);
    seq.play_with(Patch::new(instruments::Kind::Drums));
    let t = on(seq);
    let base = t
        .lane
        .sequence
        .as_ref()
        .unwrap()
        .patch
        .as_ref()
        .unwrap()
        .base();
    assert_eq!(sort(Tint::Layer, &t, base + 2, 100), Some(2));
    let own = crate::workspace::hit_name(&t, base).unwrap_or("Pad 1".into());
    assert_eq!(name(Tint::Layer, &t, base, 100), own);
    // The key below the first pad plays the last one.
    let last = instruments::PADS as u16 - 1;
    assert_eq!(sort(Tint::Layer, &t, base - 1, 100), Some(last));
}

/// Pixels of notes in the roll and in the arrangement, against the colours
/// that each choice promises, in every theme and contrast.
#[test]
fn every_choice_colours_the_notes_on_the_roll_and_in_the_clips() -> Result<()> {
    let mut a = in_roll()?;
    let levels = [20u8, 60, 100, 127];
    let mut s = a.now.session.clone();
    let mut notes: Vec<Note> = [60u8, 62, 64, 65]
        .into_iter()
        .zip(0..)
        .map(|(k, i)| note(i * session::PPQ, k, 480))
        .collect();
    notes
        .iter_mut()
        .zip(levels)
        .for_each(|(n, v)| n.velocity = v);
    s.tracks[KEYS].lane.clips = vec![session::Clip::blank()];
    s.lay_notes(KEYS, 0, BAR, notes.clone())?;
    a.now.session = s;
    a.now.id += 1;
    let whole = bytes(&a.now.session)?;
    for theme in Theme::ALL {
        for contrast in [0, 3] {
            a.dress(theme, contrast);
            for tint in Tint::ALL {
                a.midi.roll.tools.look.tint = tint;
                see(&mut a);
                a.perform(commands::index("notes.clear"))?;
                let area = a.roll_grid();
                a.midi.roll.fit(area);
                let map = look(&mut a, SIZES[0]);
                let f = a.midi.roll.frame(a.roll_grid());
                let base = crate::workspace::tint(0, KEYS);
                let ink = Ink::new(tint, a.now.session.tracks.first(), base);
                for n in &notes {
                    let want = crate::workspace::note_face(ink.of(n), n.velocity);
                    let (x, w) = f.bar(n);
                    let y = f.y(n.key.into()) + f.row - 4.;
                    let c = map.get_color(((x + w * 0.7) as i32, y as i32));
                    let got = [c.r(), c.g(), c.b()].map(u32::from);
                    let got = got[0] << 16 | got[1] << 8 | got[2];
                    let far = |s: u32| (got >> s & 255).abs_diff(want >> s & 255);
                    let worst = [0, 8, 16].map(far).into_iter().max().unwrap();
                    assert!(worst <= 1, "{theme:?} {tint:?}: {got:06x} for {want:06x}");
                }
            }
        }
    }
    a.dress(Theme::Dark, 0);
    assert!(
        bytes(&a.now.session)? == whole,
        "colours are not in the project"
    );
    Ok(())
}

/// The contrast of every colour that notes can have. How it was checked: the
/// ratio of relative luminances, between the face of a note and the rows below
/// it, between the name on the note and its face, and between small notes and
/// the body of a clip.
#[test]
fn colours_of_notes_stand_out_in_every_theme() {
    use crate::workspace::note_face;
    for theme in Theme::ALL {
        for contrast in -1..=3 {
            theme::wear(theme::Look { theme, contrast });
            // Mixed colours are those of the theme that is worn.
            let mut all: Vec<u32> = (0..16).map(numbered).collect();
            all.extend([1, 32, 64, 96, 127].map(leveled));
            all.push(NEUTRAL_HUE);
            // No worse than the colours that clips give to notes.
            let worst = |all: &[u32], v: u8| {
                let grounds = [ROLL_ROW, ROLL_SHARP, WELL, LANE];
                let seen = |c: &u32| grounds.map(|g| ratio(note_face(*c, v), g));
                all.iter().flat_map(seen).fold(f32::MAX, f32::min)
            };
            let clips: Vec<u32> = (0..40).map(|i| crate::workspace::tint(i, 0)).collect();
            for v in [1u8, 40, 80, 127] {
                let (new, old) = (worst(&all, v), worst(&clips, v));
                let what = format!("{theme:?} {contrast} at {v}");
                assert!(new >= old * 0.95, "{what}: {new:.2}, clips {old:.2}");
            }
            let strict = theme == Theme::HighContrast;
            for &c in &all {
                for v in [1u8, 40, 80, 127] {
                    let face = note_face(c, v);
                    let name = ratio(ink_on(face), face);
                    let least = if strict { 7. } else { 4.5 };
                    let what = format!("{theme:?} {contrast}: {:06x} at {v}", lookup(c));
                    assert!(name >= least, "{what}: its name has {name:.2}");
                    // The softest notes step back, except where all must be seen.
                    let least = match (strict, v) {
                        (true, _) => 4.5,
                        (_, 1) => 1.4,
                        (_, 40) => 2.,
                        _ => 2.9,
                    };
                    for ground in [ROLL_ROW, ROLL_SHARP, WELL, LANE] {
                        let seen = ratio(face, ground);
                        assert!(seen >= least, "{what}: {seen:.2} on {:06x}", lookup(ground));
                    }
                    let small = mix(c, LIFT, f32::from(v) / 127. * 0.2);
                    let seen = ratio(small, WELL);
                    assert!(seen >= 4.5, "{what}: small it has {seen:.2}");
                }
            }
            // Two numbers in a row never look alike.
            for i in 0..15 {
                let (p, q) = (lookup(numbered(i)), lookup(numbered(i + 1)));
                let far: u32 = [0, 8, 16]
                    .map(|s| (p >> s & 255).abs_diff(q >> s & 255))
                    .iter()
                    .sum();
                assert!(far > 90, "{theme:?}: {p:06x} and {q:06x}");
            }
        }
    }
    theme::wear(theme::Look::default());
}

#[test]
fn a_window_keeps_its_colours_and_an_old_profile_has_none() -> Result<()> {
    let mut a = in_roll()?;
    let plan = a.windows_plan();
    let plain = serde_json::to_string(&plan)?;
    assert!(!plain.contains("look"), "{plain}");
    a.perform(commands::index("tools.colors"))?;
    a.perform(commands::index("view.note-colors"))?;
    assert_eq!(a.note_look().tint, Tint::Pitch);
    a.perform(commands::index("view.note-colors-back"))?;
    assert_eq!(a.note_look().tint, Tint::Channel);
    a.perform(commands::index("tools.legend"))?;
    let plan = a.windows_plan();
    let kept: Vec<displays::Glass> = serde_json::from_str(&serde_json::to_string(&plan)?)?;
    a.windows_build(displays::Mode::Normal, &kept, 1, false);
    see(&mut a);
    let look = NoteLook {
        tint: Tint::Channel,
        legend: false,
        ..NoteLook::default()
    };
    assert_eq!(*a.note_look(), look);
    // The other window begins with the same and then has its own.
    a.midi.roll.tools.look = NoteLook::default();
    let old: displays::InHand = serde_json::from_str("{}")?;
    assert_eq!(old, displays::InHand::default());
    Ok(())
}

#[test]
fn the_legend_names_what_is_there_and_goes_to_the_next_choice() -> Result<()> {
    use crate::studio::roll::{tools::Act, Key, Part};
    let mut a = in_roll()?;
    let press = Roll(Part::Do(Key::Desk(Act::Tint, 1)));
    assert!(a.hits.iter().all(|h| h.action != press));
    let high = a.roll_grid().h;
    for tint in &Tint::ALL[1..] {
        a.note_tint(1)?;
        see(&mut a);
        assert_eq!(a.note_look().tint, *tint);
        assert!(a.roll_grid().h < high);
        find(&a, press);
        let poor = all_looks(&mut a, tint.name());
        assert_eq!(poor, Vec::<String>::new());
        a.dress(Theme::Dark, 0);
    }
    click(&mut a, press)?;
    super::shell_tests::go_on(&mut a)?;
    assert_eq!(a.note_look().tint, Tint::Clip);
    Ok(())
}
