// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves of notes and events as they are kept, cut, copied and changed.
use super::*;
use crate::{
    audio::automation::Owner,
    session::{
        events::{Op, LEAD},
        stretch::Progress,
        takes::Place as At,
    },
};

const P: At = At::Clip(0);
const LINE: Shape = Shape::Linear;

fn trace(to: Param) -> Trace {
    Trace {
        points: vec![
            Point::new(0, 0.2, LINE),
            Point::new(100, 0.9, Shape::Curve(0.3)),
            Point::new(240, 0.5, Shape::Hold),
        ],
        ..Trace::new(to, "Volume".into())
    }
}
fn sound() -> Session {
    let t = create("Tone".into(), |w| {
        (0..192_000).try_for_each(|i| Ok(w.write_sample((i as f32 * 0.01).sin() * 0.2)?))
    });
    Session {
        tracks: vec![t.unwrap()],
        ..Session::default()
    }
}
fn notes() -> Session {
    let mut q = Sequence::new(120, 1);
    q.notes = [(0, 60, 480), (480, 64, 960)]
        .map(|(tick, key, len)| Note {
            tick,
            key,
            len,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .to_vec();
    let t = sequence_track("Keys".into(), q, Voice::Saw, 0, &[]).unwrap();
    Session {
        tracks: vec![t],
        ..Session::default()
    }
}
fn go(s: &mut Session, picks: &[usize], op: Op) -> Result<Vec<usize>> {
    s.edit_events(0, P, picks, &op, &Progress::default())
}
fn put(s: &mut Session, picks: &[usize], t: Trace) -> Result<Vec<usize>> {
    go(s, picks, Op::Carry(Change::Put(t)))
}
fn events(s: &Session) -> &[Clip] {
    s.tracks[0].lane.clips[0].events().unwrap()
}
fn file(s: &Session) -> Vec<u8> {
    let mut out = vec![];
    s.write_to(&mut out).unwrap();
    out
}
fn reopen(s: &Session) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("curves.tcs");
    s.save(&path, false).unwrap();
    Session::open(&path).unwrap()
}
fn note(s: &mut Session, k: usize) -> &mut Carry {
    let q = s.tracks[0].lane.sequence.as_mut().unwrap();
    &mut q.notes[k].expression.carry
}

#[test]
fn a_curve_is_read_between_its_points_and_behind_them() {
    let t = Trace {
        amount: 0.4,
        points: vec![Point::new(10, 0.5, LINE), Point::new(110, 1., LINE)],
        len: 200,
        ..Trace::new(Param::Volume, String::new())
    };
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-6, "{a} {b}");
    near(t.read(0.), 0.);
    near(t.read(60.), 0.2);
    near(t.read(150.), 0.4);
    near(t.read(5_000.), 0.4);
    let l = Trace { loops: true, ..t.clone() };
    near(l.read(205.), 0.);
    near(l.read(260.), 0.2);
    // On its own clock each.
    let p = Place { beats: 0.125, frames: 35. };
    near(t.at(p), 0.2);
    near(Trace { seconds: true, ..t.clone() }.at(p), 0.1);
    near(Trace { amount: -1., ..t }.at(p), -0.5);
}

#[test]
fn equal_sets_are_one_and_bad_ones_are_refused() {
    let all = || vec![trace(Param::Volume), trace(Param::Balance)];
    let (a, b) = (Carry::new(all(), false).unwrap(), Carry::new(all(), false).unwrap());
    assert!(a == b && std::ptr::eq(a.traces(), b.traces()));
    assert!(a != Carry::new(all(), true).unwrap());
    assert_eq!(Carry::new(vec![], true).unwrap(), Carry::default());
    assert!(a.later(5, 1) != a && a.later(5, 1).near(&a) && !a.later(5, 2).near(&a));
    let bad = |f: &dyn Fn(&mut Trace)| {
        let mut t = trace(Param::Volume);
        f(&mut t);
        Carry::new(vec![t], false).is_err()
    };
    assert!(bad(&|t| t.amount = 1.1));
    assert!(bad(&|t| t.amount = f32::NAN));
    assert!(bad(&|t| t.points.clear()));
    assert!(bad(&|t| t.len = 0));
    assert!(bad(&|t| t.len = 239));
    assert!(bad(&|t| t.points[1].at = 0));
    assert!(bad(&|t| t.points[1].value = 1.5));
    assert!(bad(&|t| t.points = (0..513).map(|i| Point::new(i, 0.5, LINE)).collect()));
    // One for each setting, and eight of them.
    assert!(Carry::new(vec![trace(Param::Volume); 2], false).is_err());
    let many = |n| (0..n).map(|k| trace(Param::Send(k + 1))).collect::<Vec<_>>();
    assert!(Carry::new(many(8), false).is_ok() && Carry::new(many(9), false).is_err());
    let full = Carry::new(many(8), false).unwrap();
    assert!(full.put(trace(Param::Volume)).is_err());
    let other = Trace { amount: 0.1, ..trace(Param::Send(3)) };
    let new = full.put(other).unwrap();
    assert_eq!((new.traces().len(), new.traces()[2].amount), (8, 0.1));
}

#[test]
fn files_say_it_only_where_it_is_used() -> Result<()> {
    // Events first, whose files were of the third kind.
    let mut plain = sound();
    go(&mut plain, &[0], Op::Split(vec![LEAD + 48_000], None))?;
    let before = file(&plain);
    assert_eq!(&before[..8], b"TCSTUD03");
    assert!(!String::from_utf8_lossy(&before).contains("carry"));
    let mut s = plain.clone();
    put(&mut s, &[0, 1], trace(Param::Volume))?;
    go(&mut s, &[1], Op::Carry(Change::Steady(true)))?;
    let bytes = file(&s);
    assert_eq!(&bytes[..8], b"TCSTUD05");
    let again = reopen(&s);
    assert!(file(&again) == bytes && events(&again) == events(&s));
    // Without them nothing is left.
    go(&mut s, &[0, 1], Op::Carry(Change::Drop(Param::Volume)))?;
    assert!(file(&s) == before);
    // Notes, whose files were of the first kind.
    let plain = notes();
    let before = file(&plain);
    assert_eq!(&before[..8], b"TCSTUD01");
    assert!(!String::from_utf8_lossy(&before).contains("carry"));
    let mut s = plain.clone();
    *note(&mut s, 1) = Carry::new(vec![trace(Param::Pan)], false)?.later(7, 9);
    let bytes = file(&s);
    assert_eq!(&bytes[..8], b"TCSTUD05");
    let mut again = reopen(&s);
    assert!(file(&again) == bytes);
    assert_eq!(note(&mut again, 1), note(&mut s, 1));
    *note(&mut s, 1) = Carry::default();
    assert!(file(&s) == before);
    // What a file should not have is not taken.
    let text = serde_json::to_string(&Carry::new(vec![trace(Param::Pan)], false)?)?;
    assert!(serde_json::from_str::<Carry>(&text).is_ok());
    for (a, b) in [("\"len\":480", "\"len\":0"), ("\"traces\"", "\"other\""), ("0.5", "7.5")] {
        assert!(text.contains(a));
        assert!(serde_json::from_str::<Carry>(&text.replacen(a, b, 1)).is_err(), "{a}");
    }
    Ok(())
}

#[test]
fn parts_of_an_event_go_on_in_its_curves() -> Result<()> {
    let mut s = sound();
    put(&mut s, &[0], trace(Param::Volume))?;
    let whole = events(&s)[0].carry();
    go(&mut s, &[0], Op::Split(vec![LEAD + 24_000, LEAD + 36_000], None))?;
    let all = events(&s);
    let from: Vec<Place> = all.iter().map(|e| e.carry().place()).collect();
    let place = |beats, frames| Place { beats, frames };
    assert_eq!(from, [place(0., 0.), place(1., 24_000.), place(1.5, 36_000.)]);
    // So they are one again, but not with other curves on one of them.
    let mut one = s.clone();
    go(&mut one, &[0, 1, 2], Op::Join)?;
    assert_eq!((events(&one).len(), events(&one)[0].carry()), (1, whole));
    put(&mut s, &[1], Trace { amount: 0.1, ..trace(Param::Volume) })?;
    assert_eq!(events(&s)[1].carry().place(), place(1., 24_000.));
    for op in [Op::Join, Op::Print] {
        assert!(go(&mut s, &[0, 1], op).unwrap_err().to_string().contains("event curves"));
    }
    // One piece of sound cannot have any.
    let why = s.consolidate(0, (0, 96_000), &Progress::default());
    assert!(why.is_err_and(|e| e.to_string().contains("event curves")));
    // Copies carry what the first one does, and so do slices.
    go(&mut s, &[2], Op::Duplicate)?;
    let all = events(&s);
    assert_eq!(all[2].carry(), all[3].carry());
    // Curves of one go to many.
    let from = events(&s)[1].carry();
    go(&mut s, &[0, 3], Op::Carry(Change::All(from)))?;
    let all = events(&s);
    assert!(all[0].carry().traces() == from.traces() && all[3].carry().traces() == from.traces());
    assert_eq!(all[0].carry().place(), place(0., 0.));
    Ok(())
}

#[test]
fn notes_that_are_cut_go_on_in_their_curves() -> Result<()> {
    let mut s = notes();
    let c = Carry::new(vec![trace(Param::Volume)], false)?;
    *note(&mut s, 1) = c;
    // From half a beat into the second note, which begins on the second beat.
    s.split_clips(&[(0, 0)], 36_000)?;
    s.crop_clips(&[(0, 0), (0, 1)], None)?;
    let q = s.tracks[0].content(At::Clip(0))?;
    assert_eq!((q.notes[0].expression.carry, q.notes[1].expression.carry), (Carry::default(), c));
    let q = s.tracks[0].content(At::Clip(1))?;
    let from = q.notes[0].expression.carry;
    assert_eq!(from, c.after(240, Bpm::whole(120)));
    assert_eq!(from.place(), Place { beats: 0.5, frames: 12_000. });
    Ok(())
}

#[test]
fn devices_that_curves_name_keep_their_numbers() -> Result<()> {
    let mut s = sound();
    s.tracks[0].lane.chain = [Fx::Drive, Fx::Filter].map(Device::new).into();
    let owner = Owner::Track(0);
    let of = |s: &Session| {
        let all = automation::list(s, owner).into_iter();
        let mut all = all.filter(|p| matches!(p, Param::Insert { fx: Fx::Filter, .. }));
        all.next().unwrap()
    };
    let to = of(&s);
    put(&mut s, &[0], trace(to.clone()))?;
    assert!(s.tracks[0].lane.chain.iter().all(|d| d.id != 0));
    s.tracks[0].lane.chain.swap(0, 1);
    assert_eq!(of(&s), to);
    // Nothing new takes the place of one that is gone.
    s.tracks[0].lane.chain.remove(0);
    s.tracks[0].lane.chain.push(Device::new(Fx::Filter));
    assert_ne!(of(&s), to);
    assert!(automation::info(&s, owner, &to).is_none());
    // Its curve stays, and the project can be opened with it.
    assert!(reopen(&s).tracks[0].lane.carried() == [&to]);
    // Only so many settings of a track are followed.
    let mut s = sound();
    let cuts = (1..12).map(|k| LEAD + k * 8_000).collect();
    go(&mut s, &[0], Op::Split(cuts, None))?;
    for k in 0..8 {
        let all = (0..8).map(|n| trace(Param::Send(k as u16 * 8 + n + 1))).collect();
        go(&mut s, &[k], Op::Carry(Change::All(Carry::new(all, false)?)))?;
    }
    let before = file(&s);
    assert!(put(&mut s, &[9], trace(Param::Volume)).is_err());
    assert!(put(&mut s, &[9], trace(Param::Send(5))).is_ok());
    assert_ne!(file(&s), before);
    // The same for notes, on a device that nobody has named before.
    let mut s = notes();
    s.tracks[0].lane.chain = [Fx::Drive, Fx::Filter].map(Device::new).into();
    let to = of(&s);
    s.split_clips(&[(0, 0)], 48_000)?;
    let (mut q, voice) = (s.tracks[0].content(P)?, s.tracks[0].lane.voice);
    q.notes[0].expression.carry = Carry::new(vec![trace(to.clone())], false)?;
    s.set_content(0, P, q, voice, 0)?;
    assert_eq!(of(&s), to);
    assert!(s.tracks[0].lane.chain.iter().all(|d| d.id != 0));
    Ok(())
}

#[test]
fn sends_in_curves_follow_their_bus_to_another_project() -> Result<()> {
    let mut s = notes();
    *note(&mut s, 0) = Carry::new(vec![trace(Param::Send(3)), trace(Param::Volume)], false)?;
    s.tracks[0].lane.rename_carried(|p| {
        if let Param::Send(x) = p {
            *x += 4;
        }
        true
    });
    let to = |s: &mut Session| note(s, 0).traces().iter().map(|t| t.to.clone()).collect::<Vec<_>>();
    assert_eq!(to(&mut s), [Param::Send(7), Param::Volume]);
    s.tracks[0].lane.rename_carried(|p| !matches!(p, Param::Send(_)));
    assert_eq!(to(&mut s), [Param::Volume]);
    Ok(())
}
