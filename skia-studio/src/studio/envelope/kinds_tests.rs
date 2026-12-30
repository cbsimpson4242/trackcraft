// SPDX-License-Identifier: GPL-3.0-or-later
//! Kinds of curves on the automation page and in the inspector.
use super::super::shell_tests::see;
use super::tests::{app, keys, lane, TRACK};
use super::*;
use crate::{session::layers::Holder, studio::inspector::Field};
use auto::Layer;

const GAIN: Param = Param::Gain;
fn offset() -> Param {
    GAIN.kind(Some(Layer::Add))
}
fn scaling() -> Param {
    GAIN.kind(Some(Layer::Scale))
}
fn bytes(a: &Studio) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kinds.tcs");
    a.now.session.save(&path, false).unwrap();
    std::fs::read(path).unwrap()
}

#[test]
fn a_clips_curve_is_of_the_kind_that_was_chosen() -> Result<()> {
    let mut a = app()?;
    keys(&mut a, &[Key::Owner(1)])?;
    let clip = Owner::Clip(0, a.now.clip);
    let c = &a.now.session.tracks[0].lane.clips[a.now.clip];
    a.cursor = c.start + c.len / 2;
    a.strand_store_for_tests(clip, &GAIN)?;
    let points = lane(&a, clip, &GAIN);
    let before = bytes(&a);
    let signs = |a: &Studio| a.now.session.tracks[0].lane.clips[a.now.clip].curve_signs();
    assert_eq!(signs(&a), "=");
    for (p, sign) in [(offset(), "±"), (scaling(), "×"), (GAIN, "=")] {
        a.curve_part(Part::Do(Control::Kind), 1)?;
        assert_eq!(lane(&a, clip, &p), points, "the points stay");
        assert_eq!((signs(&a).as_str(), a.curve_param()), (sign, Some(p)));
    }
    // The way back, in steps that undo exactly.
    a.curve_part(Part::Do(Control::Kind), -1)?;
    assert_eq!(a.curve_param(), Some(scaling()));
    (0..4).try_for_each(|_| a.action(Undo))?;
    assert!(bytes(&a) == before);
    // Another curve of the same setting is added from the list.
    a.curve_part(Part::Do(Control::Add), 1)?;
    a.choose_text("gain offset")?;
    keys(&mut a, &[Key::Adjust(1)])?;
    a.curve_key(Key::Insert, false)?;
    assert_eq!(signs(&a), "=±");
    a.curve_part(Part::Do(Control::Kind), 1)?;
    assert_eq!(signs(&a), "=×");
    // On the track the same key only shows the other kinds.
    keys(&mut a, &[Key::Owner(-1)])?;
    a.curve_select(GAIN);
    let own = lane(&a, TRACK, &GAIN);
    a.curve_part(Part::Do(Control::Kind), 1)?;
    assert_eq!(a.curve_param(), Some(offset()));
    assert_eq!(lane(&a, TRACK, &GAIN), own);
    Ok(())
}

#[test]
fn the_inspector_says_and_changes_the_kind() -> Result<()> {
    let mut a = app()?;
    a.keyboard(Action::Tab(Tab::Mixer))?;
    let j = a.now.clip;
    a.strand_store_for_tests(Owner::Clip(0, j), &GAIN)?;
    see(&mut a);
    let value = |a: &Studio| {
        let mut rows = a.inspector.rows.iter();
        let row = rows.find(|r| r.field == Field::ClipCurve(0));
        row.map(|r| (r.label.to_string(), r.value.clone()))
    };
    assert_eq!(value(&a).unwrap().1, "Value");
    a.inspect_step(Field::ClipCurve(0), 1)?;
    see(&mut a);
    assert_eq!(value(&a).unwrap(), ("Gain".into(), "Offset".into()));
    a.action(Undo)?;
    see(&mut a);
    assert_eq!(value(&a).unwrap().1, "Value");
    // The same for a clip in a slot.
    let c = a.now.session.tracks[0].lane.clips[j].clone();
    a.now.session.put_slot(0, 0, Some(c))?;
    a.now.track = 0;
    a.live.slot = 0;
    a.inspect_step(Field::SlotCurve(0), -1)?;
    let c = a.now.session.held_clip(Holder::Slot(0, 0)).unwrap();
    assert_eq!(c.curves[0].param, scaling());
    // What only takes steps is never scaled, and one that is there stays.
    let s = &mut a.now.session;
    let c = &mut s.tracks[0].lane.clips[j];
    c.curves[0].param = Param::Mute;
    let at = Holder::Clip(0, j);
    assert_eq!(s.next_kind(at, &Param::Mute, -1)?, Some(Layer::Add));
    let mut other = s.tracks[0].lane.clips[j].curves[0].clone();
    other.param = Param::Mute.kind(Some(Layer::Add));
    s.tracks[0].lane.clips[j].curves.push(other);
    assert!(s.next_kind(at, &Param::Mute, 1).is_err());
    Ok(())
}

#[test]
fn curves_are_split_and_put_together_again() -> Result<()> {
    let mut a = app()?;
    let v = |t: u64, v: f32, s| Point::new(t, v, s);
    let p = vec![
        v(1_000, 0.2, Shape::Curve(0.5)),
        v(50_000, 0.7, Shape::Hold),
        v(90_000, 0.4, Shape::Linear),
    ];
    auto::store(&mut a.now.session, TRACK, &Param::Volume, p.clone())?;
    a.rebuild()?;
    a.curve_select(Param::Volume);
    let before = bytes(&a);
    a.curve_part(Part::Do(Control::Flatten), -1)?;
    assert_eq!(lane(&a, TRACK, &Param::Volume).len(), 1);
    let over = lane(&a, TRACK, &Param::Volume.kind(Some(Layer::Add)));
    assert_eq!(over.len(), 3);
    assert_eq!(over[0].shape, Shape::Curve(0.5));
    a.action(Undo)?;
    assert!(bytes(&a) == before);
    a.action(Redo)?;
    a.curve_part(Part::Do(Control::Flatten), 1)?;
    let back = lane(&a, TRACK, &Param::Volume);
    assert_eq!(back.len(), 3);
    for (a, b) in back.iter().zip(&p) {
        assert_eq!((a.at, a.shape), (b.at, b.shape));
        assert!((a.value - b.value).abs() < 1e-6);
    }
    assert!(a.control_refusal(Control::Flatten, 1).is_some());
    Ok(())
}
