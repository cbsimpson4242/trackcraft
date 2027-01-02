// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::shell_tests::*;
use super::*;
use colors::own;
use inspector::Field;
use session::range::Flag;

fn project() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.desk.help.tour = None;
    a.now.session.tracks.truncate(4);
    see(&mut a);
    Ok(a)
}
fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}
fn mixing(a: &Studio) -> &Mixing {
    a.desk.mixing.as_ref().unwrap()
}
fn shade(hue: f32, strength: f32, light: f32) -> u32 {
    let s = Shade {
        hue,
        strength,
        light,
    };
    own(s.rgb())
}
/// Open it for this, choose a colour with the keys and keep it.
fn paint(a: &mut Studio, of: Of, color: u32) -> Result<()> {
    a.color_open(Some(of))?;
    a.desk.mixing.as_mut().unwrap().take(color);
    see(a);
    keys(a, "Enter")?;
    assert!(!a.tinting(), "{}", a.status);
    Ok(())
}

/// The keys alone: rows, steps, the fixed colours, and one step to undo.
#[test]
fn keys_mix_a_color_and_keep_it_in_one_step() -> Result<()> {
    let mut a = project()?;
    a.pick_tracks(vec![1, 2]);
    a.now.session.tracks[1].lane.look.color = shade(200., 50., 40.);
    let n = steps(&a);
    run(&mut a, "color.track")?;
    see(&mut a);
    assert_eq!(mixing(&a).title, "Color of 2 tracks");
    keys(&mut a, "Right Right Left")?;
    assert_eq!(mixing(&a).value(Row::Hue), "201\u{b0}");
    keys(&mut a, "Down Shift+Right Shift+Right")?;
    assert_eq!(mixing(&a).value(Row::Light), "60%");
    keys(&mut a, "Down Shift+Left Left")?;
    assert_eq!(mixing(&a).value(Row::Strength), "39%");
    let want = shade(201., 39., 60.);
    assert_eq!(mixing(&a).choice, want);
    // The keys behind the window do nothing meanwhile.
    keys(&mut a, "M Delete")?;
    assert_eq!(steps(&a), n);
    keys(&mut a, "Enter")?;
    let of = |a: &Studio, i: usize| a.now.session.tracks[i].lane.look.color;
    assert_eq!((of(&a, 1), of(&a, 2), of(&a, 0)), (want, want, 0));
    assert_eq!(steps(&a), n + 1);
    run(&mut a, "edit.undo")?;
    assert_eq!(of(&a, 2), 0);
    // Hue goes round, and the others stop at their ends.
    run(&mut a, "color.track")?;
    keys(&mut a, "Shift+Left Shift+Left")?;
    a.desk.mixing.as_mut().unwrap().set(Row::Hue, 0.);
    keys(&mut a, "Left")?;
    assert_eq!(mixing(&a).value(Row::Hue), "359\u{b0}");
    keys(&mut a, "Tab")?;
    for _ in 0..12 {
        key(&mut a, "Page Down")?;
    }
    assert_eq!(mixing(&a).value(Row::Light), "0%");
    // From one's own the row of fixed ones goes to the first or the last.
    keys(&mut a, "Tab Tab Right")?;
    assert_eq!((mixing(&a).row, mixing(&a).choice), (Row::Fixed, 0));
    keys(&mut a, "Left")?;
    assert_eq!(mixing(&a).choice, FIXED as u32);
    keys(&mut a, "Esc")?;
    assert!(!a.tinting());
    assert_eq!((steps(&a), of(&a, 2)), (n, 0));
    Ok(())
}

/// The same by the pointer, in every part of the window.
#[test]
fn the_pointer_mixes_a_color() -> Result<()> {
    let mut a = project()?;
    a.pick_tracks(vec![0]);
    see(&mut a);
    let k = a.inspector.rows.iter().position(|r| r.field == Field::Color).unwrap();
    click(&mut a, Action::Inspect(inspector::Part::Mix(k)))?;
    assert!(a.tinting(), "{}", a.status);
    see(&mut a);
    let h = find(&a, Action::Mixing(Part::Field));
    let to = (h.x + h.w / 2., h.y + h.h * 0.25);
    drag(&mut a, (h.x + 2., h.y + 2.), to)?;
    see(&mut a);
    let m = mixing(&a);
    assert!((m.shade.hue - 180.).abs() <= 1. && (m.shade.light - 75.).abs() <= 1., "{m:?}");
    let b = find(&a, Action::Mixing(Part::Bar));
    drag(&mut a, (b.x + 1., b.y + 9.), (b.x + b.w * 0.5, b.y + 60.))?;
    assert_eq!(mixing(&a).value(Row::Strength), "50%");
    see(&mut a);
    click(&mut a, Action::Mixing(Part::More(Row::Light)))?;
    click(&mut a, Action::Mixing(Part::Less(Row::Hue)))?;
    let got = mixing(&a).choice;
    see(&mut a);
    click(&mut a, Action::Mixing(Part::Fixed(7)))?;
    assert_eq!(mixing(&a).choice, 7);
    assert!(colors::rgb(got).is_some());
    see(&mut a);
    click(&mut a, Action::Overlay(crate::bridge::Spot::Choice(0)))?;
    assert!(!a.tinting());
    assert_eq!(a.now.session.tracks[0].lane.look.color, 7);
    // A click beside the window changes nothing below it.
    run(&mut a, "color.track")?;
    see(&mut a);
    let n = steps(&a);
    a.press(5., 200.)?;
    a.release()?;
    assert!(a.tinting() && steps(&a) == n);
    click(&mut a, Action::Overlay(crate::bridge::Spot::Choice(1)))?;
    assert!(!a.tinting() && steps(&a) == n);
    Ok(())
}

/// Everything that can have one gets one, is drawn in it, and comes back from a
/// file and from the steps of undo.
#[test]
fn whatever_has_a_color_can_have_any() -> Result<()> {
    let mut a = project()?;
    a.pick_tracks(vec![2, 3]);
    run(&mut a, "track.group")?;
    let folder = a.now.session.folders[0].id;
    a.now.session.cues = vec![Flag {
        frame: 48_000,
        name: "Chorus".into(),
        ..Flag::default()
    }];
    a.now.track = 0;
    a.now.clip = 0;
    run(&mut a, "launcher.pin")?;
    see(&mut a);
    let n = steps(&a);
    let all = [
        (Of::Tracks(vec![0, 1], vec![]), 0x123456),
        (Of::Tracks(vec![], vec![folder]), 0xFEDCBA),
        (Of::Clips(vec![(0, 0), (1, 0)]), 0x00FF00),
        (Of::Slot(0, 0), 0x000000),
        (Of::Scene(0), 0xFFFFFF),
        (Of::Marker(48_000), 0x808080),
    ];
    for (k, (of, rgb)) in all.iter().enumerate() {
        paint(&mut a, of.clone(), own(*rgb))?;
        assert_eq!(a.color_of(of).unwrap().0, own(*rgb), "{of:?}");
        assert_eq!(steps(&a), n + k + 1, "{of:?}");
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    a.now.session.save(&path, false)?;
    let back = Session::open(&path)?;
    for (of, rgb) in &all {
        let was = std::mem::replace(&mut a.now.session, back.clone());
        assert_eq!(a.color_of(of).unwrap().0, own(*rgb), "{of:?}");
        a.now.session = was;
    }
    let again = dir.path().join("b.tcs");
    back.save(&again, false)?;
    assert!(std::fs::read(&path)? == std::fs::read(&again)?);
    for _ in &all {
        run(&mut a, "edit.undo")?;
    }
    for (of, _) in &all {
        assert_eq!(a.color_of(of).unwrap().0, 0, "{of:?}");
    }
    // A scene that is not there has none, and nothing else is asked for.
    assert!(a.color_refusal(Some(&Of::Scene(9_999))).is_some());
    assert!(a.color_refusal(Some(&Of::Marker(1))).is_some());
    a.now.session.cues.clear();
    assert!(run(&mut a, "color.marker").is_err() && !a.tinting());
    Ok(())
}

/// A hand gets the fixed colours by their names, and the one of its own behind
/// them. Steps go through the fixed ones alone.
#[test]
fn a_hand_gets_all_colors_in_a_list() -> Result<()> {
    let mut a = project()?;
    let mine = shade(200., 50., 40.);
    a.pick_tracks(vec![1]);
    a.now.session.tracks[1].lane.look.color = mine;
    let of = |a: &Studio| a.now.session.tracks[1].lane.look.color;
    let ask = |a: &mut Studio| {
        a.by_hand(choices::Hand::Keys, |a| a.by_choice(|a| a.track_color(1)))
    };
    ask(&mut a)?;
    let c = a.desk.choices.as_ref().context("no list")?;
    let most = session::folders::MAX_HUE as usize;
    assert_eq!(c.rows.len(), most + 2);
    assert_eq!((c.now, of(&a)), (Some(most + 1), mine));
    for (i, r) in c.rows.iter().enumerate() {
        let choice = if i > most { mine } else { i as u32 };
        assert_eq!(r.name, session::colors::name(choice));
        assert_eq!(r.hue, (i > 0).then_some(choice));
    }
    // What is there already changes nothing, and another one is one step.
    let n = steps(&a);
    keys(&mut a, "Enter")?;
    assert_eq!((of(&a), steps(&a)), (mine, n));
    ask(&mut a)?;
    a.desk.choices.as_mut().context("no list")?.at = 5;
    keys(&mut a, "Enter")?;
    assert_eq!((of(&a), steps(&a)), (5, n + 1));
    // There is no colour of its own to go back to, and a step needs no list.
    ask(&mut a)?;
    assert_eq!(a.desk.choices.as_ref().context("no list")?.rows.len(), most + 1);
    keys(&mut a, "Esc")?;
    a.track_color(1)?;
    assert_eq!((of(&a), a.desk.choices.is_some()), (6, false));
    Ok(())
}

/// A row of the inspector says what it is, takes what is typed and steps on to
/// the fixed ones. It is there for slots, scenes and markers as well.
#[test]
fn a_color_can_be_typed_into_its_row() -> Result<()> {
    let mut a = project()?;
    a.now.session.cues = vec![Flag::default()];
    a.cursor = 0;
    a.pick_tracks(vec![0]);
    run(&mut a, "marker.next").ok();
    a.arrange.flag = Some(0);
    see(&mut a);
    let go = |a: &mut Studio, field: Field, section: &str| {
        let all = &a.inspector.rows;
        let k = all.iter().position(|r| r.field == field && r.section == section);
        a.inspector.at = k.unwrap_or_else(|| panic!("no row {field:?} in {section}"));
        a.inspector.focus = true;
    };
    for (text, want, shown) in [
        ("#3fae9f", own(0x3FAE9F), "#3FAE9F"),
        ("violet", 9, "Violet"),
        ("auto", 0, "Automatic"),
        ("5", 5, "Teal"),
    ] {
        go(&mut a, Field::Color, "Track");
        a.inspect_do(Field::Color, inspector::Change::Set(text.into()))?;
        see(&mut a);
        assert_eq!(a.now.session.tracks[0].lane.look.color, want, "{text}");
        go(&mut a, Field::Color, "Track");
        assert_eq!(a.inspector.rows[a.inspector.at].value, shown);
        go(&mut a, Field::Hue, inspector::MARKER);
        let set = a.inspect_do(Field::Hue, inspector::Change::Set(text.into()));
        set?;
        assert_eq!(a.now.session.cues[0].color, want, "{text}");
    }
    let e = a.inspect_do(Field::Hue, inspector::Change::Set("mud".into()));
    assert!(e.unwrap_err().to_string().contains("#3FAE9F"));
    Ok(())
}

/// Somebody who listens hears the name that comes closest and the numbers, and
/// can set each of them.
#[test]
fn readers_hear_the_name_and_set_the_numbers() -> Result<()> {
    let mut a = project()?;
    a.pick_tracks(vec![0]);
    let mut s = access::reader::Stage::new(a);
    s.a.now.session.tracks[0].lane.look.color = shade(240., 100., 25.);
    s.key("M");
    s.key("M");
    run(&mut s.a, "color.track")?;
    s.settle();
    let d = s.find("dialog", "Color of the track");
    let said = s.says(&d.path) + &s.word(&d.path, "org.a11y.atspi.Accessible", "Description");
    assert!(said.contains("Indigo, hue 240, lightness 25%, strength 100%"), "{}", said);
    for (name, v, want) in [("Hue", 30., "30\u{b0}"), ("Lightness", 60., "60%"), ("Strength", 90., "90%")] {
        let t = s.find("slider", name);
        s.set(&t, v).map_err(|e| anyhow::anyhow!(e))?;
        s.settle();
        let row = Row::ALL.into_iter().find(|r| r.name() == name).unwrap();
        assert_eq!(mixing(&s.a).value(row), want);
    }
    let list = s.find("list", "Fixed colors");
    assert_eq!(list.children as usize, FIXED + 1);
    let teal = s.find("list item", "Teal");
    s.act(&teal, "activate");
    s.settle();
    assert_eq!(mixing(&s.a).choice, 5);
    let keep = s.find("push button", "Keep");
    s.act(&keep, "activate");
    assert!(!s.a.tinting());
    assert_eq!(s.a.now.session.tracks[0].lane.look.color, 5);
    Ok(())
}

/// Nothing of this is for messages from the network: it opens a window and asks
/// who sits here.
#[test]
fn no_message_opens_the_window() {
    let all = &commands::registry().list;
    let mine = all.iter().filter(|c| c.id.starts_with("color.") || c.id.starts_with("tint."));
    let mut n = 0;
    for c in mine {
        assert!(!control::net::host::allowed(&c.id), "{}", c.id);
        n += 1;
    }
    assert_eq!(n, 13);
}

/// Other windows go on meanwhile. What has changed there is not painted over.
#[test]
fn a_color_that_changed_meanwhile_is_asked_about() -> Result<()> {
    let mut a = project()?;
    a.pick_tracks(vec![0]);
    run(&mut a, "color.track")?;
    keys(&mut a, "Right")?;
    let was = a.desk.mixing.take();
    a.track_color(1)?;
    a.desk.mixing = was;
    assert!(a.color_key(Key::Keep).is_err() && a.tinting());
    a.color_key(Key::Cancel)?;
    assert_eq!(a.now.session.tracks[0].lane.look.color, 1);
    Ok(())
}
